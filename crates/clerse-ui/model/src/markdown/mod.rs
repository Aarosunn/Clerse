use crate::terminal_text::shown;
use formulas::{Found, MASK};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::collections::VecDeque;
use std::ops::Range;

use clerse_theme::sprig::Piece;

pub use clerse_theme::components::{
    Align, Block, Blocks, Inline, ListItem, PartsBefore, Place, Table,
};
pub use places::{Places, texts};

use addresses::{
    InCode, ends_in_address, events_with_address_marks, hide_address_marks, link_addresses,
};

mod addresses;
mod containers;
mod formulas;
mod places;

pub fn parse(text: &str, streaming: bool) -> Vec<Block> {
    if streaming {
        return read(text).0;
    }
    let (masked, formulas) = formulas::headings_for_formulas(text, false);
    let mut b = Builder {
        formulas,
        ..Builder::default()
    };
    let for_parser = hide_address_marks(&masked, masked.len(), InCode::Keep);
    let parser = Parser::new_ext(&for_parser, options());
    for (ev, _) in events_with_address_marks(&masked, &for_parser, parser) {
        b.event(ev);
    }
    b.finish_whole(text)
}

pub fn parse_with_checkboxes(text: &str) -> (Vec<Block>, Vec<usize>) {
    whole_with_checkboxes(text, Builder::default(), 0)
}

pub fn parse_file(text: &str) -> (Vec<Block>, Vec<usize>) {
    let mut b = Builder {
        soft_breaks_are_spaces: true,
        ..Builder::default()
    };
    let head = head_of_file(text);
    if let Some(head) = &head {
        b.push_block(head.block(text));
    }
    whole_with_checkboxes(text, b, head.map_or(0, |head| head.end))
}

struct Head {
    lines: Range<usize>,
    end: usize,
}

impl Head {
    fn block(&self, text: &str) -> Block {
        Block::FileHead(vec![Inline::plain(&text[self.lines.clone()])])
    }
}

fn head_of_file(text: &str) -> Option<Head> {
    let is_edge = |line: &str| line.trim_ascii_end() == "---";
    let mut lines = text.split_inclusive('\n');
    let start = lines.next().filter(|first| is_edge(first))?.len();
    let mut at = start;
    for line in lines {
        if is_edge(line) {
            return (at > start).then(|| Head {
                lines: start..at - "\n".len(),
                end: at + line.len(),
            });
        }
        if at == start && line.trim_ascii().is_empty() {
            return None;
        }
        at += line.len();
    }
    None
}

fn whole_with_checkboxes(text: &str, mut b: Builder, body_at: usize) -> (Vec<Block>, Vec<usize>) {
    let body = &text[body_at..];
    let mut bytes_of_checkboxes = vec![];
    let for_parser = hide_address_marks(body, body.len(), InCode::Keep);
    let parser = Parser::new_ext(&for_parser, options());
    for (ev, range) in events_with_address_marks(body, &for_parser, parser) {
        if matches!(ev, Event::TaskListMarker(_)) && b.mark_to_write(&ev).is_none() {
            let bracket = body[range.clone()].find('[');
            bytes_of_checkboxes.extend(bracket.map(|at| body_at + range.start + at + 1));
        }
        b.event(ev);
    }
    (b.finish_whole(text), bytes_of_checkboxes)
}

pub type Parse = fn(&str) -> (Vec<Block>, Vec<usize>);

#[derive(Debug, Default)]
pub struct Parsed {
    pub source: String,
    pub blocks: Blocks,
    pub bytes_of_checkboxes: Vec<usize>,
    pub before_each: Vec<PartsBefore>,
}

impl Parsed {
    pub fn of(source: String, parse: Parse) -> Parsed {
        let (blocks, bytes_of_checkboxes) = parse(&source);
        Parsed {
            source,
            before_each: parts_before_each(&blocks),
            blocks: blocks.into(),
            bytes_of_checkboxes,
        }
    }

    pub fn places(&self) -> Places<'_> {
        match self.blocks.iter().next() {
            Some(Block::FileHead(_)) => Places::read_file(&self.source),
            _ => Places::read(&self.source),
        }
    }
}

fn parts_before_each(blocks: &[Block]) -> Vec<PartsBefore> {
    fn checkboxes(b: &Block) -> usize {
        match b {
            Block::List { items, .. } => (items.iter())
                .map(|i| {
                    usize::from(i.task.is_some()) + i.blocks.iter().map(checkboxes).sum::<usize>()
                })
                .sum(),
            Block::Quote(inner) => inner.iter().map(checkboxes).sum(),
            _ => 0,
        }
    }
    let mut before = PartsBefore::default();
    let all = blocks.iter().map(|b| PartsBefore {
        texts: texts(std::slice::from_ref(b)).len(),
        checkboxes: checkboxes(b),
    });
    all.map(|own| {
        let here = before;
        before.texts += own.texts;
        before.checkboxes += own.checkboxes;
        here
    })
    .collect()
}

pub fn written(text: &str) -> Vec<Block> {
    let text = text.trim_end().trim_start_matches(['\r', '\n']);
    // Geist has no glyph for `\r` and none for a tab.
    plain_paragraph(text.replace("\r\n", "\n").replace('\t', "    "))
}

fn plain_paragraph(text: String) -> Vec<Block> {
    paragraph(match text.is_empty() {
        true => vec![],
        false => vec![Inline::plain(text)],
    })
}

fn options() -> Options {
    Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS
}

fn add_run(runs: &mut Vec<Inline>, run: Inline) {
    match runs.last_mut() {
        _ if run.text.is_empty() => {}
        Some(last) if last.same_style(&run) => last.text.push_str(&run.text),
        _ => runs.push(run),
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Cut {
    pub at: usize,
    pub blocks: usize,
}

pub fn parse_on(text: &str, before: Option<(&Blocks, Cut)>) -> (Blocks, Cut) {
    let (known, from) = before.map_or_else(Default::default, |(b, cut)| (b.clone(), cut));
    let (mut done, cut, defines) = read(&text[from.at..]);
    // CommonMark: a link definition holds for the whole text, also above it, so there is no cut.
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

fn read(text: &str) -> (Vec<Block>, Cut, bool) {
    let (text, formulas) = formulas::headings_for_formulas(text, true);
    let Closed {
        text: closed,
        written_len,
        fresh,
    } = close(&text);
    let for_parser = hide_address_marks(&closed, written_len, InCode::Keep);
    let parser = Parser::new_ext(&for_parser, options());
    let defines = parser.reference_definitions().iter().next().is_some();
    let mut b = Builder {
        formulas,
        ..Builder::default()
    };
    let mut depth = 0;
    let mut cut = Cut::default();
    // CommonMark: the next line can still make this one part of the block above it.
    let whole = text.rfind('\n').unwrap_or(0);
    for (ev, range) in events_with_address_marks(&closed[..written_len], &for_parser, parser) {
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

fn fit(blocks: &mut Vec<Block>) {
    fn runs(inlines: &mut Vec<Inline>) {
        inlines.shrink_to_fit();
        inlines.iter_mut().for_each(|i| i.text.shrink_to_fit());
    }
    blocks.shrink_to_fit();
    for b in blocks {
        match b {
            Block::FileHead(v) | Block::Paragraph(v) | Block::Heading { inlines: v, .. } => runs(v),
            Block::List { items, .. } => {
                items.shrink_to_fit();
                items.iter_mut().for_each(|i| fit(&mut i.blocks));
            }
            Block::Quote(inner) => fit(inner),
            Block::CodeBlock { text, .. }
            | Block::Formula(text)
            | Block::Sprig(Piece { source: text, .. }) => text.shrink_to_fit(),
            Block::Table(t) => {
                t.align.shrink_to_fit();
                t.rows.shrink_to_fit();
                for row in t.rows.iter_mut().chain([&mut t.header]) {
                    row.shrink_to_fit();
                    row.iter_mut().for_each(runs);
                }
            }
            Block::Rule => {}
        }
    }
}

fn clean_and_link(blocks: &mut [Block]) {
    fn clean(text: &mut String) {
        if let Cow::Owned(shown) = shown(text) {
            *text = shown;
        }
    }
    let runs = |v: &mut Vec<Inline>| {
        v.iter_mut().for_each(|i| clean(&mut i.text));
        link_addresses(v);
    };
    for b in blocks {
        match b {
            Block::FileHead(v) | Block::Paragraph(v) | Block::Heading { inlines: v, .. } => runs(v),
            Block::List { items, .. } => {
                items.iter_mut().for_each(|i| clean_and_link(&mut i.blocks));
            }
            Block::Quote(inner) => clean_and_link(inner),
            Block::CodeBlock { text, .. }
            | Block::Formula(text)
            | Block::Sprig(Piece { source: text, .. }) => clean(text),
            Block::Table(t) => {
                (t.rows.iter_mut().flatten().chain(&mut t.header)).for_each(runs);
            }
            Block::Rule => {}
        }
    }
}

fn shows_something(block: &Block) -> bool {
    match block {
        Block::Paragraph(v) | Block::Heading { inlines: v, .. } => {
            v.iter().any(|i| !i.text.trim().is_empty())
        }
        Block::List { items, .. } => {
            (items.iter()).any(|i| i.task.is_some() || i.blocks.iter().any(shows_something))
        }
        Block::Quote(inner) => inner.iter().any(shows_something),
        Block::FileHead(_)
        | Block::CodeBlock { .. }
        | Block::Rule
        | Block::Table { .. }
        | Block::Formula(_)
        | Block::Sprig(_) => true,
    }
}

type Row = Vec<Vec<Inline>>;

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
            Block::FileHead(v) | Block::Paragraph(v) | Block::Heading { inlines: v, .. } => {
                push(out, v);
            }
            Block::List { items, .. } => items.iter().for_each(|i| flatten(&i.blocks, out)),
            Block::Quote(inner) => flatten(inner, out),
            Block::CodeBlock { .. }
            | Block::Rule
            | Block::Table(_)
            | Block::Formula(_)
            | Block::Sprig(_) => {}
        }
    }
}

pub fn paragraph(runs: Vec<Inline>) -> Vec<Block> {
    if runs.is_empty() {
        vec![]
    } else {
        vec![Block::Paragraph(runs)]
    }
}

pub fn text_len<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> usize {
    let mut runs = vec![];
    flatten(blocks, &mut runs);
    runs.iter().map(|r| r.text.len()).sum()
}

struct OpenList {
    ordered: bool,
    start: u64,
    items: Vec<ListItem>,
}

struct OpenCode {
    lang: Option<String>,
    text: String,
}

#[derive(Default)]
struct OpenTable {
    table: Table,
    in_head: bool,
    row: Row,
}

const DEEPEST_LEVEL: usize = 10;

#[derive(Default)]
struct Builder {
    depth: usize,
    ends_in_marks: bool,
    cols: Vec<Vec<Block>>,
    lists: Vec<OpenList>,
    tasks: Vec<Option<bool>>,
    inl: Vec<Inline>,
    in_heading: bool,
    soft_breaks_are_spaces: bool,
    bold: u32,
    italic: u32,
    strike: u32,
    link: Vec<String>,
    code: Option<OpenCode>,
    table: Option<OpenTable>,
    formulas: VecDeque<Found>,
}

impl Builder {
    fn take_formula(&mut self) -> Option<Found> {
        let last = self.inl.last_mut()?;
        let before = last.text.trim_end_matches(MASK).len();
        if before == last.text.len() {
            return None;
        }
        last.text.truncate(before);
        if before == 0 {
            self.inl.pop();
        }
        self.formulas.pop_front()
    }

    fn push_block(&mut self, b: Block) {
        if self.cols.is_empty() {
            self.cols.push(vec![]);
        }
        if let Some(c) = self.cols.last_mut() {
            c.push(b);
        }
    }

    fn mark_to_write(&self, ev: &Event) -> Option<String> {
        let is_full = self.depth >= DEEPEST_LEVEL;
        match ev {
            Event::Start(Tag::BlockQuote(_)) if is_full => Some("> ".into()),
            Event::Start(Tag::Item) if is_full => match self.lists.last() {
                Some(list) if list.ordered => Some(format!("{}. ", list.start)),
                _ => Some("- ".into()),
            },
            Event::TaskListMarker(done) if self.depth > DEEPEST_LEVEL => {
                Some(if *done { "[x] " } else { "[ ] " }.into())
            }
            _ => None,
        }
    }

    fn write_mark(&mut self, mark: &str) {
        self.flush_before_marks();
        self.push_text(mark, false);
        self.ends_in_marks = true;
    }

    fn flush_before_marks(&mut self) {
        if !self.ends_in_marks {
            self.flush();
        }
    }

    fn push_text(&mut self, text: &str, code: bool) {
        if text.is_empty() {
            return;
        }
        self.ends_in_marks = false;
        let run = Inline {
            text: text.to_string(),
            bold: self.bold > 0,
            italic: self.italic > 0,
            strike: self.strike > 0,
            code,
            link: self.link.last().cloned(),
        };
        add_run(&mut self.inl, run);
    }

    fn open_text_is_empty(&self) -> bool {
        match &self.code {
            Some(code) => code.text.is_empty(),
            None => self.inl.is_empty(),
        }
    }

    fn show_source_if_blank(&mut self, source: &str) -> Option<Range<usize>> {
        self.flush();
        if self.cols.iter().flatten().any(shows_something) {
            return None;
        }
        let text = source.trim();
        *self = Builder::default();
        self.push_text(text, false);
        let from = source.len() - source.trim_start().len();
        Some(from..from + text.len())
    }

    fn flush(&mut self) {
        if !self.inl.is_empty() {
            let inl = std::mem::take(&mut self.inl);
            self.push_block(Block::Paragraph(inl));
        }
    }

    fn event(&mut self, ev: Event) {
        if let Some(code) = &mut self.code {
            match ev {
                Event::Text(t) => code.text.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    if let Some(OpenCode { lang, text }) = self.code.take() {
                        self.push_block(Block::CodeBlock { lang, text });
                    }
                }
                _ => {}
            }
            return;
        }
        if let Some(mark) = self.mark_to_write(&ev) {
            self.write_mark(&mark);
        }
        match ev {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => self.push_text(&t, false),
            Event::Code(t) => self.push_text(&t, true),
            Event::SoftBreak if self.in_heading || self.soft_breaks_are_spaces => {
                self.push_text(" ", false);
            }
            Event::SoftBreak | Event::HardBreak => self.push_text("\n", false),
            Event::Rule => {
                self.flush();
                self.push_block(Block::Rule);
            }
            Event::TaskListMarker(done) if self.depth <= DEEPEST_LEVEL => {
                if let Some(t) = self.tasks.last_mut() {
                    *t = Some(done);
                }
            }
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Heading { .. } => self.in_heading = true,
            Tag::Strong => self.bold += 1,
            Tag::Emphasis => self.italic += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link {
                link_type: LinkType::Email,
                dest_url,
                ..
            } => self.link.push(format!("mailto:{dest_url}")),
            Tag::Link { dest_url, .. } => self.link.push(dest_url.to_string()),
            Tag::BlockQuote(_) => {
                self.depth += 1;
                if self.depth <= DEEPEST_LEVEL {
                    self.flush();
                    self.cols.push(vec![]);
                }
            }
            Tag::List(start) => {
                self.flush_before_marks();
                self.lists.push(OpenList {
                    ordered: start.is_some(),
                    start: start.unwrap_or(1),
                    items: vec![],
                });
            }
            Tag::Item => {
                self.depth += 1;
                if self.depth <= DEEPEST_LEVEL {
                    self.flush();
                    self.cols.push(vec![]);
                    self.tasks.push(None);
                } else if let Some(list) = self.lists.last_mut() {
                    list.start = list.start.saturating_add(1);
                }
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
                self.code = Some(OpenCode {
                    lang,
                    text: String::new(),
                });
            }
            Tag::Table(align) => {
                self.flush();
                let align = align.into_iter().map(|a| match a {
                    Alignment::None | Alignment::Left => Align::Left,
                    Alignment::Center => Align::Center,
                    Alignment::Right => Align::Right,
                });
                let table = Table {
                    align: align.collect(),
                    ..Default::default()
                };
                self.table = Some(OpenTable {
                    table,
                    ..Default::default()
                });
            }
            Tag::TableHead => self.in_head(true),
            _ => {}
        }
    }

    fn in_head(&mut self, on: bool) {
        if let Some(t) = &mut self.table {
            t.in_head = on;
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
                self.in_heading = false;
                if let Some(found) = self.take_formula() {
                    self.flush();
                    self.push_block(match found {
                        Found::Formula(source) => Block::Formula(source),
                        Found::Piece(piece) => Block::Sprig(piece),
                        Found::Unfinished(source) => Block::Paragraph(vec![Inline::plain(source)]),
                    });
                    return;
                }
                let inlines = std::mem::take(&mut self.inl);
                self.push_block(Block::Heading {
                    level: level as u8,
                    inlines,
                });
            }
            TagEnd::BlockQuote(_) | TagEnd::Item if self.depth > DEEPEST_LEVEL => {
                self.flush();
                self.depth -= 1;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.depth -= 1;
                if let Some(inner) = self.cols.pop() {
                    self.push_block(Block::Quote(inner));
                }
            }
            TagEnd::Item => {
                self.flush();
                self.depth -= 1;
                let blocks = self.cols.pop().unwrap_or_default();
                let task = self.tasks.pop().flatten();
                if let Some(l) = self.lists.last_mut() {
                    l.items.push(ListItem { task, blocks });
                }
            }
            TagEnd::List(_) if self.depth >= DEEPEST_LEVEL => {
                self.lists.pop();
            }
            TagEnd::List(_) => {
                if let Some(OpenList {
                    ordered,
                    start,
                    items,
                }) = self.lists.pop()
                {
                    self.push_block(Block::List {
                        ordered,
                        start,
                        items,
                    });
                }
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.inl);
                if let Some(t) = &mut self.table {
                    let row = if t.in_head {
                        &mut t.table.header
                    } else {
                        &mut t.row
                    };
                    row.push(cell);
                }
            }
            TagEnd::TableHead => self.in_head(false),
            TagEnd::TableRow => {
                if let Some(t) = &mut self.table {
                    t.table.rows.push(std::mem::take(&mut t.row));
                }
            }
            TagEnd::Table => {
                if let Some(open) = self.table.take() {
                    self.push_block(Block::Table(Box::new(open.table)));
                }
            }
            _ => {}
        }
    }

    fn finish_whole(mut self, source: &str) -> Vec<Block> {
        let mut blocks = match self.show_source_if_blank(source) {
            Some(from) => plain_paragraph(shown(&source[from]).into()),
            None => self.finish(),
        };
        fit(&mut blocks);
        blocks
    }

    fn finish(self) -> Vec<Block> {
        let mut blocks = self.close();
        clean_and_link(&mut blocks);
        blocks
    }

    fn close(mut self) -> Vec<Block> {
        self.flush();
        debug_assert!(self.cols.len() <= 1, "each block that starts also ends");
        self.cols.pop().unwrap_or_default()
    }
}

#[cfg(test)]
fn close_open(text: &str) -> String {
    close(text).text
}

struct Closed {
    text: String,
    written_len: usize,
    fresh: Vec<usize>,
}

fn close(text: &str) -> Closed {
    let mut fresh = vec![0];
    let mut fence: Option<(char, usize)> = None;
    let mut tail = 0;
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
        let last = s.rsplit('\n').next().unwrap_or("").trim();
        if !last.is_empty() && last.len() < n && last.chars().all(|x| x == c) {
            s.truncate(s.rfind('\n').map_or(0, |i| i + 1));
        }
        if !s.ends_with('\n') && !s.is_empty() {
            s.push('\n');
        }
        s.extend(std::iter::repeat_n(c, n));
        return Closed {
            written_len: s.len(),
            text: s,
            fresh,
        };
    }
    let (head, para) = text.split_at(tail.min(text.len()));
    let para = without_open_link(para);
    let mut text = format!("{head}{para}");
    let hidden = hide_address_marks(&text, text.len(), InCode::Hide);
    let (kept, closing) = close_inline(&hidden[head.len()..], ends_in_address(&text));
    let written_len = head.len() + kept;
    text.truncate(written_len);
    text.push_str(&closing);
    Closed {
        text,
        written_len,
        fresh,
    }
}

fn without_open_link(p: &str) -> Cow<'_, str> {
    let b = p.as_bytes();
    let mut open = vec![];
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'`' => {
                let run = fence_len(&p[i..], '`');
                let after = i + run;
                let Some(end) = code_end(&p[after..], run) else {
                    break;
                };
                i = after + end;
                continue;
            }
            b'[' => open.push(i),
            b']' => {
                let from = open.pop().filter(|_| b.get(i + 1) == Some(&b'('));
                if let Some(from) = from
                    && let Address::Open = address(&p[i + 2..])
                {
                    let before = &p[..from];
                    let before = before.strip_suffix('!').unwrap_or(before);
                    return format!("{before}[{}](<>)", &p[from + 1..i]).into();
                }
            }
            _ => {}
        }
        i += 1;
    }
    p.into()
}

fn code_end(p: &str, run: usize) -> Option<usize> {
    let mut i = 0;
    while let Some(at) = p[i..].find('`') {
        let n = fence_len(&p[i + at..], '`');
        i += at + n;
        if n == run {
            return Some(i);
        }
    }
    None
}

enum Address {
    Open,
    Whole(usize),
    No,
}

/// `text` begins behind the `(` of a link. CommonMark: an address without blanks, or in `<>`, and a
/// title in quotes or brackets may follow it.
fn address(text: &str) -> Address {
    let ends = |s: &str, end: char| {
        let mut escaped = false;
        s.find(|c| {
            let is = c == end && !escaped;
            escaped = c == '\\' && !escaped;
            is
        })
    };
    let whole = |rest: &str| match rest.chars().next() {
        None => Address::Open,
        Some(')') => Address::Whole(text.len() - rest.len() + 1),
        Some(_) => Address::No,
    };
    let to = text.trim_start();
    let after = if let Some(inner) = to.strip_prefix('<') {
        match ends(inner, '>') {
            Some(at) => &inner[at + 1..],
            None if inner.contains('\n') => return Address::No,
            None => return Address::Open,
        }
    } else {
        let (mut depth, mut escaped) = (0, false);
        let end = to.find(|c: char| {
            let plain = !std::mem::take(&mut escaped);
            match c {
                '\\' => escaped = plain,
                '(' if plain => depth += 1,
                ')' if plain && depth == 0 => return true,
                ')' if plain => depth -= 1,
                _ => return c.is_whitespace(),
            }
            false
        });
        match end {
            Some(at) => &to[at..],
            None => return Address::Open,
        }
    };
    let title = after.trim_start();
    let close = match title.chars().next() {
        Some(quote @ ('"' | '\'')) => quote,
        Some('(') => ')',
        _ => return whole(title),
    };
    if title.len() == after.len() {
        return Address::No;
    }
    let inner = &title[1..];
    match ends(inner, close) {
        Some(at) => whole(inner[at + 1..].trim_start()),
        None => Address::Open,
    }
}

fn fence_len(s: &str, c: char) -> usize {
    s.chars().take_while(|x| *x == c).count()
}

/// CommonMark: `` ``` `` or `~~~`, 3 or more, indented at most 3 spaces.
fn open_fence(line: &str) -> Option<(char, usize)> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return None;
    }
    let c = t.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = fence_len(t, c);
    // CommonMark: the info string of a backtick fence has no backticks, else it is inline code.
    (n >= 3 && !(c == '`' && t[n..].contains('`'))).then_some((c, n))
}

fn close_inline(p: &str, ends_in_address: bool) -> (usize, String) {
    let cs: Vec<char> = p.chars().collect();
    let n = cs.len();
    let mut stack: Vec<(char, usize)> = vec![];
    let mut code: Option<usize> = None;
    let mut cut = n;
    let mut i = 0;
    while i < n {
        let c = cs[i];
        if code.is_none() && cs[i..].starts_with(&[']', '(']) {
            let rest: String = cs[i + 2..].iter().collect();
            if let Address::Whole(len) = address(&rest) {
                i += 2 + rest[..len].chars().count();
                continue;
            }
        }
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
            let is_open = || match ends_in_address {
                true => stack.iter().any(|s| s.0 == c),
                false => stack.last().is_some_and(|s| s.0 == c),
            };
            if !closed_any {
                if can_open {
                    stack.extend(widths.iter().map(|w| (c, *w)));
                } else if at_end && (!can_close || is_open()) {
                    cut = i;
                }
            }
        }
        i = j;
    }
    let mut written: String = cs[..cut].iter().collect();
    let open = code.is_some() || !stack.is_empty();
    if open {
        written.truncate(written.trim_end().len());
    }
    let mut closing = String::new();
    if let Some(w) = code {
        closing.extend(std::iter::repeat_n('`', w));
    }
    for (c, w) in stack.iter().rev() {
        closing.extend(std::iter::repeat_n(*c, *w));
    }
    (written.len(), closing)
}

#[cfg(test)]
mod tests;
