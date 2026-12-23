//! Markdown text to blocks, for Claude's replies, and your own messages as written. Pure: no gpui, no I/O, never panics.
//!
//! The data types live in `clerse-theme` (the components that draw them); this module only builds
//! them from text with `pulldown-cmark`. Raw HTML is kept as plain text, never interpreted.

use crate::terminal_text::shown;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::borrow::Cow;

pub use clerse_theme::components::{Block, Blocks, Inline, ListItem};

/// Parse `text`. `streaming`: the reply is still arriving, so first close what is open at the end
/// (see [`close_open`]) to keep raw markers from flashing at the tail.
pub fn parse(text: &str, streaming: bool) -> Vec<Block> {
    if streaming {
        return read(text).0;
    }
    let mut b = Builder::default();
    for ev in Parser::new_ext(text, options()) {
        b.event(ev);
    }
    let mut blocks = b.finish();
    fit(&mut blocks); // a finished reply is kept as long as its chat is on the canvas
    blocks
}

/// A message of yours, as you wrote it (UX page `.bubble`: its text, `white-space: pre-wrap`): each
/// line break and indent stands, and no character is read as Markdown.
pub fn written(text: &str) -> Vec<Block> {
    let text = text.trim_end().trim_start_matches(['\r', '\n']);
    // Neither has a glyph.
    let text = text.replace("\r\n", "\n").replace('\t', "    ");
    paragraph(match text.is_empty() {
        true => vec![],
        false => vec![Inline::plain(text)],
    })
}

fn options() -> Options {
    Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS
}

/// A place in a text on its way where a block begins that nothing before it reaches into: however
/// the text goes on, the blocks before it stay as they are, and the rest reads the same alone.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Cut {
    pub at: usize,
    /// How many blocks stand before it.
    pub blocks: usize,
}

/// [`parse`] of a text on its way, and the last [`Cut`] in it. `before`: the blocks of this text when
/// it was shorter, with their cut; what is before that must be the same. Only the rest is parsed.
pub fn parse_on(text: &str, before: Option<(&Blocks, Cut)>) -> (Blocks, Cut) {
    let (known, from) = before.map_or_else(Default::default, |(b, cut)| (b.clone(), cut));
    let (mut done, cut, defines) = read(&text[from.at..]);
    if defines && from.at > 0 {
        return parse_on(text, None);
    }
    let rest = done.split_off(cut.blocks);
    let cut = Cut {
        at: from.at + cut.at,
        blocks: from.blocks + cut.blocks,
    };
    (known.grown(from.blocks, done, rest), cut)
}

/// The blocks of a text on its way, the last [`Cut`] in it, and whether it defines a link: that holds
/// for the whole text, also for what is above it, so there is no cut then.
fn read(text: &str) -> (Vec<Block>, Cut, bool) {
    let (closed, fresh) = close(text);
    let parser = Parser::new_ext(&closed, options());
    let defines = parser.reference_definitions().iter().next().is_some();
    let mut b = Builder::default();
    let mut depth = 0;
    let mut cut = Cut::default();
    // A line that is not whole yet can still become part of the block above it.
    let whole = text.rfind('\n').unwrap_or(0);
    for (ev, range) in parser.into_offset_iter() {
        if depth == 0 && matches!(ev, Event::Start(_) | Event::Rule) {
            let at = closed[..range.start].rfind('\n').map_or(0, |i| i + 1);
            if at < whole && !defines && fresh.binary_search(&at).is_ok() {
                cut = Cut {
                    at,
                    blocks: b.cols.first().map_or(0, Vec::len),
                };
            }
        }
        match ev {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        b.event(ev);
    }
    (b.finish(), cut, defines)
}

/// Gives back the room for more that lists and texts have while they are built: a list makes room
/// for four at once, and most hold one.
fn fit(blocks: &mut Vec<Block>) {
    fn runs(inlines: &mut Vec<Inline>) {
        inlines.shrink_to_fit();
        inlines.iter_mut().for_each(|i| i.text.shrink_to_fit());
    }
    blocks.shrink_to_fit();
    for b in blocks {
        match b {
            Block::Paragraph(v) | Block::Heading { inlines: v, .. } => runs(v),
            Block::List { items, .. } => {
                items.shrink_to_fit();
                items.iter_mut().for_each(|i| fit(&mut i.blocks));
            }
            Block::Quote(inner) => fit(inner),
            Block::CodeBlock { text, .. } => text.shrink_to_fit(),
            Block::Table { header, rows } => {
                rows.shrink_to_fit();
                for row in rows.iter_mut().chain([header]) {
                    row.shrink_to_fit();
                    row.iter_mut().for_each(runs);
                }
            }
            Block::Rule => {}
        }
    }
}

/// Drops the codes for a terminal from all texts: a reply quotes the output of a command.
fn without_codes(blocks: &mut [Block]) {
    fn clean(text: &mut String) {
        if let Cow::Owned(shown) = shown(text) {
            *text = shown;
        }
    }
    let runs = |v: &mut Vec<Inline>| v.iter_mut().for_each(|i| clean(&mut i.text));
    for b in blocks {
        match b {
            Block::Paragraph(v) | Block::Heading { inlines: v, .. } => runs(v),
            Block::List { items, .. } => {
                items.iter_mut().for_each(|i| without_codes(&mut i.blocks));
            }
            Block::Quote(inner) => without_codes(inner),
            Block::CodeBlock { text, .. } => clean(text),
            Block::Table { header, rows } => {
                (rows.iter_mut().flatten().chain(header)).for_each(runs);
            }
            Block::Rule => {}
        }
    }
}

/// One table row: its cells, each a run of inlines.
type Row = Vec<Vec<Inline>>;

/// Inline-only text of `blocks`, in order: paragraphs, headings, list items and quotes flattened
/// to runs joined by single spaces; code blocks, rules and tables contribute nothing.
fn flatten<'a>(blocks: impl IntoIterator<Item = &'a Block>, out: &mut Vec<Inline>) {
    fn push(out: &mut Vec<Inline>, runs: &[Inline]) {
        if runs.is_empty() {
            return;
        }
        if !out.is_empty() {
            out.push(Inline::plain(" "));
        }
        out.extend(runs.iter().cloned());
    }
    for b in blocks {
        match b {
            Block::Paragraph(v) | Block::Heading { inlines: v, .. } => push(out, v),
            Block::List { items, .. } => items.iter().for_each(|i| flatten(&i.blocks, out)),
            Block::Quote(inner) => flatten(inner, out),
            Block::CodeBlock { .. } | Block::Rule | Block::Table { .. } => {}
        }
    }
}

/// One plain paragraph from runs (fixtures and error lines): no runs, no blocks.
pub fn paragraph(runs: Vec<Inline>) -> Vec<Block> {
    if runs.is_empty() {
        vec![]
    } else {
        vec![Block::Paragraph(runs)]
    }
}

/// Characters of visible text in `blocks` (the canvas's low-zoom bars size by it).
pub fn text_len<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> usize {
    let mut runs = vec![];
    flatten(blocks, &mut runs);
    runs.iter().map(|r| r.text.len()).sum()
}

#[derive(Default)]
struct Builder {
    /// Open block containers, innermost last: the root, quotes, list items.
    cols: Vec<Vec<Block>>,
    /// Open lists: (ordered, start, finished items). Parallel to the items being built in `cols`.
    lists: Vec<(bool, u64, Vec<ListItem>)>,
    /// Task state of each open item.
    tasks: Vec<Option<bool>>,
    /// Inline text of the block being read (tight list items have no paragraph, so this is flushed
    /// whenever a block starts or ends).
    inl: Vec<Inline>,
    bold: u32,
    italic: u32,
    strike: u32,
    link: Vec<String>,
    /// Open code block: (language, text so far).
    code: Option<(Option<String>, String)>,
    /// Open table: (header, rows, row being read); `in_head` says where cells go.
    table: Option<(Row, Vec<Row>, Row)>,
    in_head: bool,
}

impl Builder {
    fn push_block(&mut self, b: Block) {
        if self.cols.is_empty() {
            self.cols.push(vec![]);
        }
        if let Some(c) = self.cols.last_mut() {
            c.push(b);
        }
    }

    fn push_text(&mut self, text: &str, code: bool) {
        if text.is_empty() {
            return;
        }
        let i = Inline {
            text: text.to_string(),
            bold: self.bold > 0,
            italic: self.italic > 0,
            strike: self.strike > 0,
            code,
            link: self.link.last().cloned(),
        };
        match self.inl.last_mut() {
            Some(last) if last.same_style(&i) => last.text.push_str(&i.text),
            _ => self.inl.push(i),
        }
    }

    /// End the paragraph in progress, if it has any text.
    fn flush(&mut self) {
        if !self.inl.is_empty() {
            let inl = std::mem::take(&mut self.inl);
            self.push_block(Block::Paragraph(inl));
        }
    }

    fn event(&mut self, ev: Event) {
        // Inside a code block, only text matters.
        if let Some((_, buf)) = &mut self.code {
            match ev {
                Event::Text(t) => buf.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    if let Some((lang, text)) = self.code.take() {
                        self.push_block(Block::CodeBlock { lang, text });
                    }
                }
                _ => {}
            }
            return;
        }
        match ev {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => self.push_text(&t, false),
            Event::Code(t) => self.push_text(&t, true),
            Event::SoftBreak => self.push_text(" ", false),
            Event::HardBreak => self.push_text("\n", false),
            Event::Rule => {
                self.flush();
                self.push_block(Block::Rule);
            }
            Event::TaskListMarker(done) => {
                if let Some(t) = self.tasks.last_mut() {
                    *t = Some(done);
                }
            }
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Strong => self.bold += 1,
            Tag::Emphasis => self.italic += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => self.link.push(dest_url.to_string()),
            Tag::BlockQuote(_) => {
                self.flush();
                self.cols.push(vec![]);
            }
            Tag::List(start) => {
                self.flush();
                self.lists
                    .push((start.is_some(), start.unwrap_or(1), vec![]));
            }
            Tag::Item => {
                self.flush();
                self.cols.push(vec![]);
                self.tasks.push(None);
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let lang = match kind {
                    CodeBlockKind::Fenced(l) => l
                        .split_whitespace()
                        .next()
                        .filter(|l| !l.is_empty())
                        .map(str::to_string),
                    CodeBlockKind::Indented => None,
                };
                self.code = Some((lang, String::new()));
            }
            Tag::Table(_) => {
                self.flush();
                self.table = Some((vec![], vec![], vec![]));
            }
            Tag::TableHead => self.in_head = true,
            // Paragraph, Heading, HtmlBlock, TableRow, TableCell, images: nothing to open; their
            // text lands in `inl` and the matching end flushes it.
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                self.link.pop();
            }
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.flush(),
            TagEnd::Heading(level) => {
                let inlines = std::mem::take(&mut self.inl);
                self.push_block(Block::Heading {
                    level: level as u8,
                    inlines,
                });
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                if let Some(inner) = self.cols.pop() {
                    self.push_block(Block::Quote(inner));
                }
            }
            TagEnd::Item => {
                self.flush();
                let blocks = self.cols.pop().unwrap_or_default();
                let task = self.tasks.pop().flatten();
                if let Some(l) = self.lists.last_mut() {
                    l.2.push(ListItem { task, blocks });
                }
            }
            TagEnd::List(_) => {
                if let Some((ordered, start, items)) = self.lists.pop() {
                    self.push_block(Block::List {
                        ordered,
                        start,
                        items,
                    });
                }
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.inl);
                if let Some((head, _, row)) = &mut self.table {
                    if self.in_head {
                        head.push(cell);
                    } else {
                        row.push(cell);
                    }
                }
            }
            TagEnd::TableHead => self.in_head = false,
            TagEnd::TableRow => {
                if let Some((_, rows, row)) = &mut self.table {
                    rows.push(std::mem::take(row));
                }
            }
            TagEnd::Table => {
                if let Some((header, rows, _)) = self.table.take() {
                    self.push_block(Block::Table { header, rows });
                }
            }
            _ => {}
        }
    }

    fn finish(self) -> Vec<Block> {
        let mut blocks = self.close();
        without_codes(&mut blocks);
        blocks
    }

    fn close(mut self) -> Vec<Block> {
        self.flush();
        // Anything still open (cannot happen with a well-formed event stream) is closed outward.
        while self.cols.len() > 1 {
            let inner = self.cols.pop().unwrap_or_default();
            self.push_block(Block::Quote(inner));
        }
        self.cols.pop().unwrap_or_default()
    }
}

/// Streaming heuristic: close what is open at the end of `text` so the tail renders as formatting,
/// not raw markers. Two cases, both only look at the end:
/// 1. an unclosed code fence gets a closing fence (and a half-typed closing fence is dropped);
/// 2. in the last paragraph (after the last blank line outside a fence), an unclosed backtick span
///    and unclosed `**` `*` `_` `~~` get their closers, and a marker with nothing after it yet
///    (`"a **"`) is dropped. A marker only opens when it is followed by non-space (`"a * b"` stays
///    plain), only closes when it follows non-space, and `_` does not open inside a word.
///
/// Not handled: a half-typed link (`[text](ht`) still shows its raw tail until the `)` arrives.
#[cfg(test)]
fn close_open(text: &str) -> String {
    close(text).0
}

/// [`close_open`], and where in `text` it begins anew: from there on it does the same as for the rest
/// alone.
fn close(text: &str) -> (String, Vec<usize>) {
    let mut fresh = vec![0];
    let mut fence: Option<(char, usize)> = None;
    let mut tail = 0; // byte offset where the last paragraph starts
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim();
        match fence {
            Some((c, n)) => {
                if fence_len(t, c) >= n && t.chars().all(|x| x == c) {
                    fence = None;
                    tail = pos + line.len();
                    fresh.push(tail);
                }
            }
            None => {
                if t.is_empty() {
                    tail = pos + line.len();
                    fresh.push(tail);
                } else if let Some(f) = open_fence(line) {
                    fence = Some(f);
                }
            }
        }
        pos += line.len();
    }
    if let Some((c, n)) = fence {
        let mut s = text.to_string();
        // A closing fence still being typed ("``") would show as code text.
        let last = s.rsplit('\n').next().unwrap_or("").trim();
        if !last.is_empty() && last.len() < n && last.chars().all(|x| x == c) {
            s.truncate(s.rfind('\n').map_or(0, |i| i + 1));
        }
        if !s.ends_with('\n') && !s.is_empty() {
            s.push('\n');
        }
        s.extend(std::iter::repeat_n(c, n));
        return (s, fresh);
    }
    let (head, para) = text.split_at(tail.min(text.len()));
    (format!("{head}{}", close_inline(para)), fresh)
}

/// Length of the run of `c` at the start of `s`.
fn fence_len(s: &str, c: char) -> usize {
    s.chars().take_while(|x| *x == c).count()
}

/// `` ``` `` or `~~~` (3 or more) opening a fenced block on this line, indented at most 3 spaces.
fn open_fence(line: &str) -> Option<(char, usize)> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return None;
    }
    let c = t.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = fence_len(t, c);
    // A backtick fence's info string cannot contain backticks (else it is inline code).
    (n >= 3 && !(c == '`' && t[n..].contains('`'))).then_some((c, n))
}

/// Close the inline markers left open in `p` (see [`close_open`]).
fn close_inline(p: &str) -> String {
    let cs: Vec<char> = p.chars().collect();
    let n = cs.len();
    let mut stack: Vec<(char, usize)> = vec![]; // open emphasis markers: (char, width)
    let mut code: Option<usize> = None; // open backtick span: width
    let mut cut = n; // chars kept (trailing dangling marker dropped)
    let mut i = 0;
    while i < n {
        let c = cs[i];
        if !matches!(c, '`' | '*' | '_' | '~') {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < n && cs[j] == c {
            j += 1;
        }
        let run = j - i;
        let prev = if i > 0 { Some(cs[i - 1]) } else { None };
        let next = cs.get(j).copied();
        let at_end = j == n;
        if c == '`' {
            match code {
                Some(w) if w == run => code = None,
                Some(_) => {}
                None => {
                    code = Some(run);
                    if at_end {
                        cut = i;
                        code = None;
                    }
                }
            }
        } else if code.is_none() && !(c == '~' && run < 2) {
            let can_close = prev.is_some_and(|p| !p.is_whitespace())
                && !(c == '_' && next.is_some_and(char::is_alphanumeric));
            let can_open = next.is_some_and(|x| !x.is_whitespace())
                && !(c == '_' && prev.is_some_and(char::is_alphanumeric));
            // Widths: `*` and `_` are 1 or 2 (a longer run is a pile of both); `~~` is 2.
            let widths: Vec<usize> = if c == '~' {
                vec![2; run / 2]
            } else {
                let mut w = vec![2; run / 2];
                if run % 2 == 1 {
                    w.push(1);
                }
                w
            };
            let mut closed_any = false;
            if can_close {
                for w in &widths {
                    if stack.last() == Some(&(c, *w)) {
                        stack.pop();
                        closed_any = true;
                    }
                }
            }
            if !closed_any {
                if can_open {
                    stack.extend(widths.iter().map(|w| (c, *w)));
                } else if at_end && (!can_close || stack.last().is_some_and(|s| s.0 == c)) {
                    // A marker that opens nothing, or a half-typed closer ("**bold*"): drop it.
                    cut = i;
                }
            }
        }
        i = j;
    }
    let mut out: String = cs[..cut].iter().collect();
    let open = code.is_some() || !stack.is_empty();
    if open {
        out.truncate(out.trim_end().len());
    }
    if let Some(w) = code {
        out.extend(std::iter::repeat_n('`', w));
    }
    for (c, w) in stack.iter().rev() {
        out.extend(std::iter::repeat_n(*c, *w));
    }
    out
}

#[cfg(test)]
mod tests;
