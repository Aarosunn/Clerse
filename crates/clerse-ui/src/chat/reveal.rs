//! A streamed reply shown the page's way (ux.html demo `demoStep`, `.cwin .prose .w`): words come
//! in at a steady pace, not in the lumps the CLI sends them in, and each fades in as it lands.
//!
//! The reply's text arrives in deltas of any size at any time; what is shown runs behind it at
//! [`BASE_CPS`], faster when it falls behind so the backlog is gone within about [`CATCH_UP`]
//! seconds, and never ahead of it. The newest [`FADE`] seconds of text fade from transparent to
//! full (a ramp over the last `rate * FADE` characters: each character is full [`FADE`] seconds
//! after it landed).
//!
//! Pure: blocks and seconds in, blocks and lengths out. Lengths count the bytes of the visible
//! text (`text_bytes`), cut on character boundaries.

use std::collections::HashMap;
use std::hash::Hash;

use clerse_theme::components::{Block, Inline, ListItem};

/// Steady pace, characters per second: the page streams one or two words every 40-110 ms
/// (about 18 words, ~110 characters, a second).
pub const BASE_CPS: f32 = 110.;
/// A backlog is shown within about this many seconds: the pace rises with it.
pub const CATCH_UP: f32 = 0.4;
/// How long a character takes to fade in (`.cwin .prose .w { animation: word .34s }`).
pub const FADE: f32 = 0.34;
/// A frame longer than this (the app was busy or hidden) counts as this long, so a stall is not
/// followed by a jump.
const MAX_STEP: f32 = 0.1;
/// How far the first step after a rest goes.
const FIRST_STEP: f32 = 1. / 60.;

/// The bytes of text `blocks` show: inline runs, code block text, table cells.
pub fn text_bytes(blocks: &[Block]) -> usize {
    blocks.iter().map(block_bytes).sum()
}

fn inlines_bytes(v: &[Inline]) -> usize {
    v.iter().map(|i| i.text.len()).sum()
}

fn block_bytes(b: &Block) -> usize {
    match b {
        Block::Paragraph(v) | Block::Heading { inlines: v, .. } => inlines_bytes(v),
        Block::List { items, .. } => items.iter().map(|i| text_bytes(&i.blocks)).sum(),
        Block::CodeBlock { text, .. } => text.len(),
        Block::Quote(inner) => text_bytes(inner),
        Block::Rule => 0,
        Block::Table { header, rows } => {
            let cells = |r: &Vec<Vec<Inline>>| r.iter().map(|c| inlines_bytes(c)).sum::<usize>();
            cells(header) + rows.iter().map(cells).sum::<usize>()
        }
    }
}

/// The largest char boundary of `s` at or below `n`.
fn floor(s: &str, n: usize) -> usize {
    let mut n = n.min(s.len());
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    n
}

/// `blocks` with only their first `n` bytes of text (see [`text_bytes`]): what is shown of a
/// reply while it is revealed. A block is left out until a byte of it is due; a table and a rule
/// come whole once reached.
pub fn take_text(blocks: &[Block], n: usize) -> Vec<Block> {
    let mut left = n;
    take_blocks(blocks, &mut left)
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
        Block::Table { .. } => {
            *left = left.saturating_sub(block_bytes(b));
            b.clone()
        }
    }
}

/// One reply being revealed: how much of it shows, the pace it runs at, and when its newest
/// text landed (for the fade).
#[derive(Clone, Debug, PartialEq)]
pub struct Reveal {
    /// Bytes shown (fractional between frames).
    shown: f32,
    /// Seconds of the last step.
    at: Option<f64>,
    /// (seconds, bytes shown then) for the last [`FADE`] seconds, oldest first, plus the one
    /// before them: where the text stood `FADE` seconds ago is where the fade starts.
    trail: std::collections::VecDeque<(f64, f32)>,
    /// Seconds when the newest shown byte landed.
    landed: f64,
    /// At the last step everything received showed and had faded in.
    resting: bool,
}

impl Reveal {
    /// A reply first seen while it streams, with `already` bytes in it, at `now` seconds: those
    /// show at once and in full (the window opened on a reply under way), what comes after is
    /// paced.
    pub fn new(already: usize, now: f64) -> Self {
        Reveal {
            shown: already as f32,
            at: Some(now),
            trail: [(now - f64::from(FADE), already as f32)].into(),
            landed: f64::NEG_INFINITY,
            resting: false,
        }
    }

    /// Move on to `now` seconds with `total` bytes received.
    pub fn step(&mut self, total: usize, now: f64) {
        let total = total as f32;
        let mut dt = self
            .at
            .map_or(0., |at| (now - at) as f32)
            .clamp(0., MAX_STEP);
        if self.resting && total > self.shown {
            // Nothing was drawn while it rested: the text that ends the rest shows from now on.
            dt = dt.min(FIRST_STEP);
            self.trail.push_back((now - f64::from(dt), self.shown));
        }
        self.at = Some(now);
        if self.shown > total {
            // The text shrank (an edit, a retry in place): show what there is, nothing fades.
            self.shown = total;
            self.trail.clear();
        }
        let rate = BASE_CPS.max((total - self.shown) / CATCH_UP);
        let was = self.shown;
        self.shown = (self.shown + rate * dt).min(total);
        if self.shown > was {
            self.landed = now;
        }
        self.trail.push_back((now, self.shown));
        let since = now - f64::from(FADE);
        while self.trail.len() > 1 && self.trail[1].0 <= since {
            self.trail.pop_front();
        }
        self.resting = self.settled(total as usize);
    }

    /// Bytes to show now.
    pub fn shown(&self) -> usize {
        self.shown as usize
    }

    /// What shows at `now` (the time of the last step): the first `shown` bytes, the ones after
    /// `fade_from` fading in.
    pub fn view(&self) -> Shown {
        let now = self.at.unwrap_or(0.);
        let since = now - f64::from(FADE);
        // Where the text stood FADE seconds ago (between two samples, by time).
        let from = match (self.trail.front(), self.trail.get(1)) {
            (Some(&(t0, s0)), Some(&(t1, s1))) if t0 < since && since < t1 => {
                s0 + (s1 - s0) * ((since - t0) / (t1 - t0)) as f32
            }
            (Some(&(_, s0)), _) => s0,
            (None, _) => self.shown,
        };
        let newest = (((now - self.landed) / f64::from(FADE)) as f32).clamp(0., 1.);
        let shown = self.shown();
        Shown {
            shown,
            fade_from: (from as usize).min(shown),
            newest,
        }
    }

    /// Everything received shows and has faded in.
    fn settled(&self, total: usize) -> bool {
        let v = self.view();
        v.shown >= total && (v.fade_from >= v.shown || v.newest >= 1.)
    }
}

/// What a window shows of one reply this frame: its first `shown` bytes; those from `fade_from`
/// on fade in, from full opacity at `fade_from` down to `newest` (0..1) at the last byte.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub shown: usize,
    pub fade_from: usize,
    pub newest: f32,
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
    /// Step every reply to `now` (seconds). `replies`: each reply in the window as (key, bytes
    /// received, still streaming). A reply first seen streaming starts with what it already has;
    /// one first seen finished is never paced. A reveal ends once a finished reply shows
    /// everything and has faded in. Returns what to show of each paced reply.
    pub fn step(&mut self, replies: &[(K, usize, bool)], now: f64) -> HashMap<K, Shown> {
        let mut out = HashMap::new();
        let mut keep = HashMap::new();
        for &(key, total, streaming) in replies {
            let mut r = match self.replies.remove(&key) {
                Some(r) => r,
                None if streaming => Reveal::new(total, now),
                None => continue,
            };
            r.step(total, now);
            if !streaming && r.settled(total) {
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
        assert_eq!(take_text(&blocks, 2), vec![para("h")]);
        assert_eq!(take_text(&blocks, 3), vec![para("hé")]);
        assert_eq!(
            take_text(&blocks, 9),
            vec![
                para("héllo "),
                Block::Heading {
                    level: 2,
                    inlines: vec![Inline::plain("Ne")],
                }
            ]
        );
        assert_eq!(
            take_text(&blocks, 14),
            vec![
                blocks[0].clone(),
                blocks[1].clone(),
                Block::CodeBlock {
                    lang: None,
                    text: "let".into(),
                }
            ]
        );
        assert_eq!(take_text(&blocks, 100), blocks);
        assert_eq!(take_text(&blocks, 0), vec![]);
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
        let Block::List { items, .. } = &take_text(std::slice::from_ref(&list), 4)[0] else {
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

    /// The page's pace: words arrive steadily; a lump the CLI sends at once is spread out.
    #[test]
    fn a_lump_of_text_is_shown_at_a_steady_pace_not_at_once() {
        let mut r = Reveal::new(0, 0.);
        let mut shown = vec![];
        // 300 bytes land in one delta; 60 frames a second.
        for f in 1..=120 {
            r.step(300, f as f64 / 60.);
            shown.push(r.shown());
        }
        assert!(shown[0] > 0 && shown[0] < 30, "first frame: {}", shown[0]);
        // Every frame adds a little (at most a 13th of the backlog a frame), nothing jumps.
        for w in shown.windows(2) {
            assert!(w[1] - w[0] <= 13, "{shown:?}");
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
        let mut r = Reveal::new(10, 0.);
        assert_eq!(
            r.shown(),
            10,
            "what a reply had when first seen shows at once"
        );
        assert_eq!(r.view().fade_from, 10, "and in full");
        r.step(12, 1.);
        assert_eq!(r.shown(), 12);
        r.step(5, 1.);
        assert_eq!(r.shown(), 5);
        // A long stall does not jump: one step counts as MAX_STEP at most.
        r.step(10_000, 6.);
        assert!(r.shown() < 5 + 10_000 / 4, "{}", r.shown());
    }

    /// Each character is full FADE seconds after it landed: the fade starts where the text stood
    /// FADE seconds ago, and the newest byte is transparent as it lands, full FADE seconds later.
    #[test]
    fn the_fade_covers_what_landed_in_the_last_fade_seconds() {
        let mut r = Reveal::new(0, 0.);
        let mut t = 0.;
        while t < 1. {
            t += 1. / 60.;
            r.step(10_000, t);
        }
        let v = r.view();
        let s_then = {
            let mut q = Reveal::new(0, 0.);
            let mut u = 0.;
            while u < t - f64::from(FADE) - 1e-9 {
                u += 1. / 60.;
                q.step(10_000, u);
            }
            q.shown()
        };
        // Within one frame's step (about 50 bytes at this backlog).
        assert!(
            (v.fade_from as i64 - s_then as i64).abs() < 80,
            "{v:?} vs {s_then}"
        );
        assert!(v.newest < 0.1, "the newest byte just landed: {v:?}");
        // Caught up and waiting: the tail fades to full over FADE seconds.
        let mut r = Reveal::new(0, 0.);
        let mut t = 0.;
        while r.shown() < 20 {
            t += 1. / 60.;
            r.step(20, t);
        }
        assert!(r.view().newest < 0.1, "{:?}", r.view());
        r.step(20, t + f64::from(FADE) / 2.);
        let half = r.view().newest;
        assert!((half - 0.5).abs() < 0.05, "{half}");
        r.step(20, t + f64::from(FADE));
        assert_eq!(r.view().newest, 1.);
    }

    #[test]
    fn a_reply_that_says_nothing_new_rests_and_goes_on_from_where_it_was() {
        let mut rs: Reveals<u8> = Reveals::default();
        rs.step(&[(1, 0, true)], 0.);
        assert!(!rs.moving(), "nothing to show yet");
        let mut t = 0.;
        while t < 1. {
            t += 1. / 60.;
            rs.step(&[(1, 40, true)], t);
            if t < f64::from(FADE) {
                assert!(rs.moving(), "the last words still fade at {t}");
            }
        }
        assert!(!rs.moving(), "all of it shows");
        // A tool ran for ten seconds; the text after it comes in word by word, faint at first.
        let s = rs.step(&[(1, 60, true)], t + 10.)[&1];
        assert!((41..45).contains(&s.shown), "{s:?}");
        assert_eq!(s.fade_from, 40, "{s:?}");
        assert!(rs.moving());
    }

    #[test]
    fn reveals_pace_only_replies_seen_streaming_and_end_once_shown_and_faded() {
        let mut rs: Reveals<u8> = Reveals::default();
        // Reply 1 is already finished when first seen: never paced. Reply 2 streams.
        let out = rs.step(&[(1, 500, false), (2, 0, true)], 0.);
        assert!(!out.contains_key(&1));
        assert_eq!(out[&2].shown, 0);
        let out = rs.step(&[(1, 500, false), (2, 200, true)], 0.1);
        let s = out[&2];
        assert!(s.shown > 0 && s.shown < 200, "{s:?}");
        assert!(s.fade_from < s.shown, "{s:?}");
        // It finishes; the reveal runs on until everything is shown and faded, then ends.
        let mut t = 0.1;
        let mut last = s.shown;
        loop {
            t += 1. / 60.;
            let out = rs.step(&[(1, 500, false), (2, 200, false)], t);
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
