//! A streamed reply shown the page's way (ux.html demo `demoStep`, `.cwin .prose .w`): words come
//! in at a steady pace, not in the lumps the CLI sends them in, and each fades in as it lands.
//!
//! The reply's text arrives in deltas of any size at any time; what is shown runs behind it at
//! [`BASE_CPS`], faster when it falls behind so the backlog is gone within about [`CATCH_UP`]
//! seconds. A word lands whole when its turn comes and fades in as one, however long it is
//! ([`word_at`] says what a word is). The last one received may not be whole yet: it waits for its
//! end, but no longer than [`WORD_WAIT`]; what comes of it after that lands as it arrives.
//!
//! Pure: blocks and seconds in, blocks and lengths out. Lengths count the bytes of the visible
//! text (`text_bytes`), cut on character boundaries.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;

use clerse_theme::components::{
    Block, Blocks, FADE_PIECES, Fade, Inline, ListItem, block_bytes, inlines_bytes, text_bytes,
};
use clerse_theme::motion::WORD_IN;

/// Steady pace, characters per second: the page streams one or two words every 40-110 ms
/// (about 18 words, ~110 characters, a second).
pub const BASE_CPS: f32 = 110.;
/// A backlog is shown within about this many seconds: the pace rises with it.
pub const CATCH_UP: f32 = 0.4;
/// How long a word takes to fade in, seconds (`.cwin .prose .w { animation: word .34s }`).
pub const FADE: f32 = WORD_IN.ms as f32 / 1000.;
/// How long a word whose end has not arrived is held back, seconds.
pub const WORD_WAIT: f32 = 0.25;
/// Words land at least this far apart, seconds, the ones due by then together: so no more than
/// [`FADE_PIECES`] fade at a time.
const LAND_GAP: f32 = FADE / (FADE_PIECES - 1) as f32;
/// A word takes up no more of the pace than this many characters: after a long address the text
/// goes on, as on the page, where each word takes the same time.
const LONG_WORD: f32 = 24.;
/// A frame longer than this (the app was busy or hidden) counts as this long, so a stall is not
/// followed by a jump.
const MAX_STEP: f32 = 0.1;
/// How far the first step after a rest goes.
const FIRST_STEP: f32 = 1. / 60.;

/// The largest char boundary of `s` at or below `n`.
fn floor(s: &str, n: usize) -> usize {
    let mut n = n.min(s.len());
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    n
}

/// `blocks` with only their first `n` bytes of text (see [`text_bytes`]): what is shown of a
/// reply while it is revealed. A block is left out until a byte of it is due, and so is a table's
/// row; its later cells are empty until then. A rule comes whole once reached. The blocks before the
/// one that is cut are those of `blocks`, not copies: a long reply is taken again in each frame.
pub fn take_text(blocks: &Blocks, n: usize) -> Blocks {
    let mut left = n;
    let whole = blocks.iter().take_while(|b| {
        let bytes = block_bytes(b);
        let whole = bytes < left;
        left -= if whole { bytes } else { 0 };
        whole
    });
    let whole = whole.count();
    blocks.cut_after(whole, |after| take_blocks(after, &mut left))
}

fn take_blocks(blocks: &[Block], left: &mut usize) -> Vec<Block> {
    let mut out = vec![];
    for b in blocks {
        if *left == 0 {
            break;
        }
        out.push(take_block(b, left));
    }
    out
}

fn take_inlines(v: &[Inline], left: &mut usize) -> Vec<Inline> {
    let mut out = vec![];
    for i in v {
        if *left == 0 {
            break;
        }
        if i.text.len() <= *left {
            *left -= i.text.len();
            out.push(i.clone());
        } else {
            let cut = floor(&i.text, *left);
            *left = 0;
            if cut > 0 {
                out.push(Inline {
                    text: i.text[..cut].to_string(),
                    ..i.clone()
                });
            }
        }
    }
    out
}

fn take_block(b: &Block, left: &mut usize) -> Block {
    match b {
        Block::Paragraph(v) => Block::Paragraph(take_inlines(v, left)),
        Block::Heading { level, inlines } => Block::Heading {
            level: *level,
            inlines: take_inlines(inlines, left),
        },
        Block::List {
            ordered,
            start,
            items,
        } => {
            let mut taken = vec![];
            for it in items {
                if *left == 0 {
                    break;
                }
                taken.push(ListItem {
                    task: it.task,
                    blocks: take_blocks(&it.blocks, left),
                });
            }
            Block::List {
                ordered: *ordered,
                start: *start,
                items: taken,
            }
        }
        Block::CodeBlock { lang, text } => {
            let cut = floor(text, *left);
            *left -= cut.min(*left);
            if cut < text.len() {
                *left = 0;
            }
            Block::CodeBlock {
                lang: lang.clone(),
                text: text[..cut].to_string(),
            }
        }
        Block::Quote(inner) => Block::Quote(take_blocks(inner, left)),
        Block::Rule => Block::Rule,
        Block::Table { header, rows } => {
            let mut cells =
                |r: &Vec<Vec<Inline>>| r.iter().map(|c| take_inlines(c, left)).collect();
            let header = cells(header);
            let mut taken = vec![];
            for r in rows {
                let r: Vec<_> = cells(r);
                if r.iter().all(Vec::is_empty) {
                    break;
                }
                taken.push(r);
            }
            Block::Table {
                header,
                rows: taken,
            }
        }
    }
}

/// Whether a word ends between two characters that follow each other: before the first letter after
/// a space (the space goes with the word before it), and on both sides of a character of a script
/// that is written without spaces.
fn breaks(a: char, b: char) -> bool {
    !b.is_whitespace() && (a.is_whitespace() || is_wide(a) || is_wide(b))
}

/// Chinese and Japanese characters and their punctuation.
fn is_wide(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

/// A word of a reply: where it begins and ends in its text, and whether its end has arrived.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Word {
    pub start: usize,
    pub end: usize,
    pub whole: bool,
}

/// The word that byte `at` of the text of `blocks` is in: up to the next space, with it, or to the
/// end of the block, the list item or the cell. The last word of a text that still grows is not
/// known to be whole. Reads the block that `at` is in and only sums up the ones before it.
pub fn word_at<'a>(blocks: impl IntoIterator<Item = &'a Block>, at: usize) -> Word {
    let mut f = Finder {
        at,
        pos: 0,
        start: 0,
        end: None,
        prev: None,
    };
    f.blocks(blocks);
    Word {
        start: f.start,
        end: f.end.unwrap_or(f.pos),
        whole: f.end.is_some() || f.prev.is_none_or(|c| c.is_whitespace() || is_wide(c)),
    }
}

struct Finder {
    at: usize,
    /// How far it has read.
    pos: usize,
    /// The last word's start at or before `at`.
    start: usize,
    /// The end of the word, once found: nothing is read after that.
    end: Option<usize>,
    /// The character before `pos`; `None` where a block starts.
    prev: Option<char>,
}

impl Finder {
    /// A word begins at `p`.
    fn mark(&mut self, p: usize) {
        if p <= self.at {
            self.start = p;
        } else if self.end.is_none() {
            self.end = Some(p);
        }
    }

    /// What follows is no part of the word before it.
    fn part(&mut self) {
        self.mark(self.pos);
        self.prev = None;
    }

    fn text(&mut self, s: &str) {
        if self.end.is_some() {
            return;
        }
        for (i, c) in s.char_indices() {
            if self.prev.is_some_and(|p| breaks(p, c)) {
                self.mark(self.pos + i);
                if self.end.is_some() {
                    return;
                }
            }
            self.prev = Some(c);
        }
        self.pos += s.len();
    }

    fn inlines(&mut self, v: &[Inline]) {
        for i in v {
            self.text(&i.text);
        }
    }

    fn blocks<'a>(&mut self, blocks: impl IntoIterator<Item = &'a Block>) {
        for b in blocks {
            let bytes = block_bytes(b);
            if bytes == 0 {
                continue;
            }
            self.part();
            if self.end.is_some() {
                return;
            }
            if self.pos + bytes <= self.at {
                self.pos += bytes;
                continue;
            }
            match b {
                Block::Paragraph(v) | Block::Heading { inlines: v, .. } => self.inlines(v),
                Block::List { items, .. } => {
                    for i in items {
                        self.blocks(&i.blocks);
                    }
                }
                Block::CodeBlock { text, .. } => self.text(text),
                Block::Quote(inner) => self.blocks(inner),
                Block::Rule => {}
                Block::Table { header, rows } => {
                    for cell in header.iter().chain(rows.iter().flatten()) {
                        if inlines_bytes(cell) > 0 {
                            self.part();
                            self.inlines(cell);
                        }
                    }
                }
            }
        }
    }
}

/// One reply being revealed: how much of it shows, the pace it runs at, and when its newest
/// words landed (for the fade).
#[derive(Clone, Debug, PartialEq)]
pub struct Reveal {
    /// How far the pace has come, in bytes: a word lands when it gets there.
    paced: f32,
    /// Bytes shown.
    shown: usize,
    /// Seconds of the last step.
    at: f64,
    /// Bytes shown in full, before the first of `landed`.
    full: usize,
    /// (seconds, bytes shown from then on) of the words that still fade, oldest first.
    landed: VecDeque<(f64, usize)>,
    /// Where the word that waits for its end starts, and since when.
    waits: Option<(usize, f64)>,
    /// At the last step everything received showed and had faded in.
    resting: bool,
}

impl Reveal {
    /// A reply first seen while it streams, with `already` bytes in it, at `now` seconds: those
    /// show at once and in full (the window opened on a reply under way), what comes after is
    /// paced.
    pub fn new(already: usize, now: f64) -> Self {
        Reveal {
            paced: already as f32,
            shown: already,
            at: now,
            full: already,
            landed: VecDeque::new(),
            waits: None,
            resting: false,
        }
    }

    /// Move on to `now` seconds with `blocks` received; `streaming`: more of it may come.
    pub fn step<'a, B>(&mut self, blocks: B, streaming: bool, now: f64)
    where
        B: Copy + IntoIterator<Item = &'a Block>,
    {
        let total = text_bytes(blocks);
        let mut dt = ((now - self.at) as f32).clamp(0., MAX_STEP);
        if self.resting && total > self.shown {
            // Nothing was drawn while it rested: the text that ends the rest shows from now on.
            dt = dt.min(FIRST_STEP);
        }
        self.at = now;
        if self.shown > total {
            // The text shrank (an edit, a retry in place): show what there is, nothing fades.
            (self.shown, self.full) = (total, total);
            self.landed.clear();
        }
        let all = total as f32;
        self.paced = self.paced.min(all);
        let rate = BASE_CPS.max((all - self.paced) / CATCH_UP);
        self.paced = (self.paced + rate * dt).min(all);
        while let Some(&(at, to)) = self.landed.front()
            && now - at >= f64::from(FADE)
        {
            self.full = to;
            self.landed.pop_front();
        }
        let last = self.landed.back().map_or(f64::NEG_INFINITY, |l| l.0);
        if self.paced > self.shown as f32 && now - last >= f64::from(LAND_GAP) {
            let to = self.due(blocks, streaming);
            if to > self.shown {
                self.shown = to;
                self.landed.push_back((now, to));
                self.paced = self.paced.max(to as f32 - LONG_WORD);
            }
        }
        self.resting = self.settled(total);
    }

    /// How much may show: up to the end of the word the pace is in.
    fn due<'a>(&mut self, blocks: impl IntoIterator<Item = &'a Block>, streaming: bool) -> usize {
        let word = word_at(blocks, self.paced.ceil() as usize - 1);
        // A word of which some shows goes on as it comes.
        if word.whole || !streaming || self.shown > word.start {
            self.waits = None;
            return word.end;
        }
        let since = match self.waits {
            Some((start, since)) if start == word.start => since,
            _ => self.at,
        };
        self.waits = Some((word.start, since));
        if self.at - since >= f64::from(WORD_WAIT) {
            word.end
        } else {
            word.start
        }
    }

    /// What shows at the time of the last step.
    pub fn view(&self) -> Shown {
        let mut from = self.full;
        let words = self.landed.iter().map(|&(at, to)| {
            let bytes = to - std::mem::replace(&mut from, to);
            (bytes, WORD_IN.at((self.at - at) as f32 * 1000.))
        });
        Shown {
            shown: self.shown,
            fade: Fade::new(words),
        }
    }

    /// Everything received shows and has faded in.
    fn settled(&self, total: usize) -> bool {
        self.shown >= total && self.landed.is_empty()
    }
}

/// What a window shows of one reply this frame: its first `shown` bytes, the newest of them fading
/// in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub shown: usize,
    pub fade: Fade,
}

/// The replies of a window being revealed, by key.
#[derive(Debug)]
pub struct Reveals<K> {
    replies: HashMap<K, Reveal>,
}

impl<K> Default for Reveals<K> {
    fn default() -> Self {
        Reveals {
            replies: HashMap::new(),
        }
    }
}

impl<K: Copy + Eq + Hash> Reveals<K> {
    /// Reply `key` is on its way or not all shown yet. The others say nothing to [`Self::step`].
    pub fn paces(&self, key: K) -> bool {
        self.replies.keys().any(|k| *k == key)
    }

    /// Step every reply to `now` (seconds). `replies`: each reply in the window as (key, what was
    /// received, still streaming). A reply first seen streaming starts with what it already has;
    /// one first seen finished is never paced. A reveal ends once a finished reply shows
    /// everything and has faded in. Returns what to show of each paced reply.
    pub fn step<'a, B>(&mut self, replies: &[(K, B, bool)], now: f64) -> HashMap<K, Shown>
    where
        B: Copy + IntoIterator<Item = &'a Block>,
    {
        let mut out = HashMap::new();
        let mut keep = HashMap::new();
        for &(key, blocks, streaming) in replies {
            let mut r = match self.replies.remove(&key) {
                Some(r) => r,
                None if streaming => Reveal::new(text_bytes(blocks), now),
                None => continue,
            };
            r.step(blocks, streaming, now);
            if !streaming && r.resting {
                continue;
            }
            out.insert(key, r.view());
            keep.insert(key, r);
        }
        self.replies = keep;
        out
    }

    /// Some of the text received is not shown in full yet: the window wants the next frame.
    pub fn moving(&self) -> bool {
        self.replies.values().any(|r| !r.resting)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn para(t: &str) -> Block {
        Block::Paragraph(vec![Inline::plain(t)])
    }

    fn shared(blocks: &[Block]) -> Blocks {
        blocks.to_vec().into()
    }

    #[test]
    fn take_text_cuts_on_a_char_boundary_and_leaves_out_blocks_not_reached() {
        let blocks = vec![
            para("héllo "),
            Block::Heading {
                level: 2,
                inlines: vec![Inline::plain("Next")],
            },
            Block::CodeBlock {
                lang: None,
                text: "let x = 1;".into(),
            },
        ];
        assert_eq!(text_bytes(&blocks), 7 + 4 + 10);
        // "h" + "é" is 3 bytes; 2 would split the é.
        assert_eq!(take_text(&shared(&blocks), 2), vec![para("h")]);
        assert_eq!(take_text(&shared(&blocks), 3), vec![para("hé")]);
        assert_eq!(
            take_text(&shared(&blocks), 9),
            vec![
                para("héllo "),
                Block::Heading {
                    level: 2,
                    inlines: vec![Inline::plain("Ne")],
                }
            ]
        );
        assert_eq!(
            take_text(&shared(&blocks), 14),
            vec![
                blocks[0].clone(),
                blocks[1].clone(),
                Block::CodeBlock {
                    lang: None,
                    text: "let".into(),
                }
            ]
        );
        assert_eq!(take_text(&shared(&blocks), 100), blocks);
        assert_eq!(take_text(&shared(&blocks), 0), vec![]);
    }

    /// A long reply is taken in every frame.
    #[test]
    fn take_text_copies_only_the_block_that_is_cut() {
        let blocks = shared(&[para("one "), para("two "), para("three")]);
        let taken = take_text(&blocks, 10);
        assert_eq!(taken, [para("one "), para("two "), para("th")]);
        assert!((0..2).all(|i| std::ptr::eq(&taken[i], &blocks[i])));
    }

    #[test]
    fn take_text_walks_list_items_and_keeps_styles() {
        let list = Block::List {
            ordered: false,
            start: 1,
            items: vec![
                ListItem {
                    task: None,
                    blocks: vec![Block::Paragraph(vec![
                        Inline::plain("a ").bold(),
                        Inline::plain("b"),
                    ])],
                },
                ListItem {
                    task: Some(false),
                    blocks: vec![para("cd")],
                },
            ],
        };
        let Block::List { items, .. } = &take_text(&shared(std::slice::from_ref(&list)), 4)[0]
        else {
            panic!("a list")
        };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0], {
            let Block::List { items, .. } = &list else {
                unreachable!()
            };
            items[0].clone()
        });
        assert_eq!(items[1].blocks, vec![para("c")]);
        assert_eq!(items[1].task, Some(false));
    }

    #[test]
    fn a_table_comes_cell_by_cell() {
        let row = |a: &str, b: &str| vec![vec![Inline::plain(a)], vec![Inline::plain(b)]];
        let table = Block::Table {
            header: row("Key", "Does"),
            rows: vec![row("j", "down"), row("k", "up")],
        };
        let Block::Table { header, rows } = &take_text(&shared(std::slice::from_ref(&table)), 8)[0]
        else {
            panic!("a table")
        };
        assert_eq!(header, &row("Key", "Does"));
        assert_eq!(rows, &[vec![vec![Inline::plain("j")], vec![]]]);
        assert_eq!(
            take_text(&shared(std::slice::from_ref(&table)), 100),
            vec![table]
        );
    }

    #[test]
    fn a_word_ends_at_a_space_a_block_and_between_chinese_characters() {
        let word = |blocks: &[Block], at| {
            let w = word_at(blocks, at);
            (w.start, w.end, w.whole)
        };
        let two = [para("Each mes"), para("sage")];
        assert_eq!(word(&two, 0), (0, 5, true), "with its space");
        assert_eq!(word(&two, 5), (5, 8, true), "the block ends");
        assert_eq!(word(&two, 9), (8, 12, false), "the text ends, not the word");
        // Styles do not end a word.
        let styled = [Block::Paragraph(vec![
            Inline::plain("un").bold(),
            Inline::plain("done, then"),
        ])];
        assert_eq!(word(&styled, 1), (0, 8, true));
        assert_eq!(word(&styled, 6), (0, 8, true));
        let mixed = [para("see \u{6587}\u{4ef6}a.rs now")];
        assert_eq!(word(&mixed, 4), (4, 7, true));
        assert_eq!(word(&mixed, 7), (7, 10, true));
        assert_eq!(word(&mixed, 10), (10, 15, true));
        let list = [Block::List {
            ordered: false,
            start: 1,
            items: ["one", "two"]
                .map(|t| ListItem {
                    task: None,
                    blocks: vec![para(t)],
                })
                .into(),
        }];
        assert_eq!(word(&list, 2), (0, 3, true), "the item ends");
    }

    /// The text of `blocks` in one piece, as its lengths count.
    fn flat(blocks: &[Block]) -> String {
        let one = |v: &[Inline]| v.iter().map(|i| i.text.as_str()).collect::<String>();
        let Block::Paragraph(v) = &blocks[0] else {
            panic!("one paragraph")
        };
        one(v)
    }

    /// `text` arriving as `pieces` (seconds, bytes received by then), shown at 60 frames a second
    /// until it rests: (seconds, what shows, whether it is all there).
    fn played(text: &str, pieces: &[(f64, usize)]) -> Vec<(f64, Shown, bool)> {
        let mut r = Reveal::new(0, 0.);
        let mut out = vec![];
        for f in 1..1200 {
            let t = f64::from(f) / 60.;
            let got = pieces.iter().rfind(|p| p.0 <= t).map_or(0, |p| p.1);
            let blocks = [para(&text[..got])];
            assert_eq!(flat(&blocks).len(), text_bytes(&blocks));
            r.step(&blocks, got < text.len(), t);
            out.push((t, r.view(), got == text.len()));
            if got == text.len() && r.resting {
                return out;
            }
        }
        panic!("it never rests");
    }

    /// The opacity of each byte that shows.
    fn opacities(s: &Shown) -> Vec<f32> {
        let mut out = vec![1.; s.shown];
        let mut end = s.shown;
        for (bytes, alpha) in s.fade.pieces().collect::<Vec<_>>().into_iter().rev() {
            out[end - bytes..end].fill(alpha);
            end -= bytes;
        }
        out
    }

    /// The page's fade: a word lands whole and unseen, and each of its letters is as bright as the
    /// others until it is full. What shows never gets fainter.
    #[test]
    fn words_land_whole_and_fade_in_as_one() {
        let text =
            "Each message row has a parent_id; a branch is a second child of the same reply. "
                .repeat(6);
        // Pieces of 7 bytes end anywhere in a word.
        let pieces: Vec<_> = (0..=text.len().div_ceil(7))
            .map(|i| (i as f64 * 0.03, (i * 7).min(text.len())))
            .collect();
        let mut before: Vec<f32> = vec![];
        for (t, s, _) in played(&text, &pieces) {
            let now = opacities(&s);
            assert!(now.len() >= before.len(), "nothing goes away");
            for (i, a) in now.iter().enumerate() {
                match before.get(i) {
                    Some(b) => assert!(a >= b, "byte {i} at {t}: {b} to {a}"),
                    None => assert_eq!(*a, 0., "byte {i} lands unseen at {t}"),
                }
            }
            assert!(
                s.shown == 0 || text[..s.shown].ends_with(' '),
                "cut in a word at {t}: {:?}",
                &text[..s.shown]
            );
            let mut at = 0;
            for word in text[..s.shown].split_inclusive(' ') {
                let of = &now[at..at + word.len()];
                assert!(of.iter().all(|a| a == &of[0]), "{word:?} at {t}: {of:?}");
                at += word.len();
            }
            before = now;
        }
        assert!(before.iter().all(|a| *a == 1.) && before.len() == text.len());
    }

    /// The CLI stops within a word: it is held back for a moment, not for good, and the rest of it
    /// fades in beside what shows.
    #[test]
    fn a_word_that_grows_goes_on_without_a_jump() {
        let text = "Each message";
        let shows = played(text, &[(0., 8), (2., text.len())]);
        let first = shows.iter().find(|s| s.1.shown > 5).unwrap();
        assert_eq!(first.1.shown, 8, "\"mes\"");
        let held = first.0 - shows.iter().find(|s| s.1.shown == 5).unwrap().0;
        assert!(held < f64::from(WORD_WAIT) + 0.1, "{held}");
        assert!(held > f64::from(WORD_WAIT) - 0.1, "{held}");
        let rest = shows.iter().find(|s| s.1.shown == text.len()).unwrap();
        assert!(rest.0 - 2. < 0.05, "no second wait: {}", rest.0);
        assert_eq!(opacities(&rest.1)[7..9], [1., 0.]);
        // It comes on in time: nobody sees that it was in two pieces.
        let shows = played(text, &[(0., 8), (0.1, text.len())]);
        assert!(
            shows
                .iter()
                .all(|s| [0, 5, text.len()].contains(&s.1.shown))
        );
    }

    /// An address, and text without spaces, do not hold up what comes after them.
    #[test]
    fn a_long_word_does_not_hold_the_text_back() {
        let path =
            "/home/user/projects/clerse/crates/clerse-ui/src/chat/window/reveal.rs ".repeat(2);
        let path = path.trim_end().replace(' ', "/");
        let text = format!("See {path} for more of it.");
        let shows = played(&text, &[(0., text.len())]);
        let at = |n: usize| shows.iter().find(|s| s.1.shown >= n).unwrap().0;
        assert_eq!(
            shows
                .iter()
                .filter(|s| s.1.shown > 4)
                .map(|s| s.1.shown)
                .min(),
            Some(4 + path.len() + 1),
            "it lands whole"
        );
        assert!(at(text.len()) - at(5) < 0.5, "the words after it follow");
        // One that never ends is shown as it comes, after one wait.
        let endless = "x".repeat(400);
        let pieces: Vec<_> = (0..=40)
            .map(|i| (f64::from(i) * 0.1, i as usize * 10))
            .collect();
        for (t, s, _) in played(&endless, &pieces) {
            let got = pieces.iter().rfind(|p| p.0 <= t - 0.35).map_or(0, |p| p.1);
            assert!(s.shown >= got, "{} of {got} at {t}", s.shown);
        }
        // Chinese comes in as steadily as words do.
        let shows = played(&"\u{6587}\u{4ef6}\u{5939}".repeat(40), &[(0., 360)]);
        for s in shows.windows(2) {
            assert!(s[1].1.shown - s[0].1.shown <= 36, "{:?}", s[1]);
        }
    }

    /// The page's pace: words arrive steadily; a lump the CLI sends at once is spread out.
    #[test]
    fn a_lump_of_text_is_shown_at_a_steady_pace_not_at_once() {
        let blocks = [para(&"words ".repeat(50))];
        let mut r = Reveal::new(0, 0.);
        let mut shown = vec![];
        // 300 bytes land in one delta; 60 frames a second.
        for f in 1..=120 {
            r.step(&blocks, true, f64::from(f) / 60.);
            shown.push(r.view().shown);
        }
        assert!(shown[0] > 0 && shown[0] < 30, "first frame: {}", shown[0]);
        // Words land every other frame: at most two 13ths of the backlog and the word it ends in.
        for w in shown.windows(3) {
            assert!(w[2] - w[0] <= 2 * 13 + 6, "{shown:?}");
        }
        // The backlog is gone in well under the page's own pace (50 words, ~2.7 s there).
        let at = shown
            .iter()
            .position(|&s| s == 300)
            .expect("all shown in two seconds");
        assert!((at as f32) / 60. < 1.5, "{at}");
    }

    #[test]
    fn a_reply_never_shows_more_than_arrived_and_follows_a_shrink() {
        let text = |n: usize| [para(&"a ".repeat(n / 2))];
        let mut r = Reveal::new(10, 0.);
        assert_eq!(
            r.view().shown,
            10,
            "what a reply had when first seen shows at once"
        );
        assert_eq!(r.view().fade, Fade::default(), "and in full");
        r.step(&text(12), true, 1.);
        assert_eq!(r.view().shown, 12);
        r.step(&text(6), true, 1.);
        assert_eq!(r.view().shown, 6);
        assert_eq!(r.view().fade, Fade::default());
        // A long stall does not jump: one step counts as MAX_STEP at most.
        r.step(&text(10_000), true, 6.);
        assert!(r.view().shown < 6 + 10_000 / 4, "{:?}", r.view());
    }

    #[test]
    fn a_reply_that_says_nothing_new_rests_and_goes_on_from_where_it_was() {
        let text = |n: usize| [para(&"abc ".repeat(n / 4))];
        let mut rs: Reveals<u8> = Reveals::default();
        rs.step(&[(1, &vec![], true)], 0.);
        assert!(!rs.moving(), "nothing to show yet");
        let mut t = 0.;
        while t < 1. {
            t += 1. / 60.;
            rs.step(&[(1, &text(40), true)], t);
            if t < f64::from(FADE) {
                assert!(rs.moving(), "the last words still fade at {t}");
            }
        }
        assert!(!rs.moving(), "all of it shows");
        // A tool ran for ten seconds; the text after it comes in word by word, unseen at first.
        let s = rs.step(&[(1, &text(60), true)], t + 10.)[&1];
        assert_eq!(s.shown, 44, "{s:?}");
        assert_eq!(s.fade.pieces().collect::<Vec<_>>(), [(4, 0.)], "{s:?}");
        assert!(rs.moving());
    }

    #[test]
    fn reveals_pace_only_replies_seen_streaming_and_end_once_shown_and_faded() {
        let (done, blocks) = (
            vec![para(&"x ".repeat(250))],
            vec![para(&"abc ".repeat(50))],
        );
        let mut rs: Reveals<u8> = Reveals::default();
        // Reply 1 is already finished when first seen: never paced. Reply 2 streams.
        let out = rs.step(&[(1, &done, false), (2, &vec![], true)], 0.);
        assert!(!out.contains_key(&1));
        assert_eq!(out[&2].shown, 0);
        let out = rs.step(&[(1, &done, false), (2, &blocks, true)], 0.1);
        let s = out[&2];
        assert!(s.shown > 0 && s.shown < 200, "{s:?}");
        assert!(s.fade.pieces().count() > 0, "{s:?}");
        // It finishes; the reveal runs on until everything is shown and faded, then ends.
        let mut t = 0.1;
        let mut last = s.shown;
        loop {
            t += 1. / 60.;
            let out = rs.step(&[(1, &done, false), (2, &blocks, false)], t);
            if out.is_empty() {
                break;
            }
            let s = out[&2];
            assert!(s.shown >= last, "never goes back");
            last = s.shown;
            assert!(t < 3., "the reveal ends");
        }
        assert_eq!(last, 200, "all of it showed before the end");
    }
}
