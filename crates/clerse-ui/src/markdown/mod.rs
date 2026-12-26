use crate::terminal_text::shown;
use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::ops::Range;

pub use clerse_theme::components::{Block, Blocks, Inline, ListItem};
pub use places::{Place, Places, texts};

mod containers;
mod places;

pub fn parse(text: &str, streaming: bool) -> Vec<Block> {
    if streaming {
        return read(text).0;
    }
    let mut b = Builder::default();
    for (ev, _) in events_with_whole_addresses(text, text.len(), Parser::new_ext(text, options())) {
        b.event(ev);
    }
    let mut blocks = b.finish();
    fit(&mut blocks);
    blocks
}

pub fn written(text: &str) -> Vec<Block> {
    let text = text.trim_end().trim_start_matches(['\r', '\n']);
    // Geist has no glyph for `\r` and none for a tab.
    let text = text.replace("\r\n", "\n").replace('\t', "    ");
    paragraph(match text.is_empty() {
        true => vec![],
        false => vec![Inline::plain(text)],
    })
}

fn options() -> Options {
    Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS
}

fn events_with_whole_addresses<'a>(
    source: &'a str,
    added_marks_from: usize,
    parser: Parser<'a>,
) -> impl Iterator<Item = (Event<'a>, Range<usize>)> {
    let mut starts_in_address = vec![];
    let mut text_from = 0;
    let written = move |range: &Range<usize>| {
        &source[range.start.min(added_marks_from)..range.end.min(added_marks_from)]
    };
    parser.into_offset_iter().map(move |(ev, range)| {
        let mark_len = match ev {
            Event::Start(Tag::Emphasis) | Event::End(TagEnd::Emphasis) => 1,
            Event::Start(Tag::Strong) | Event::End(TagEnd::Strong) => 2,
            Event::Start(Tag::Strikethrough) | Event::End(TagEnd::Strikethrough) => {
                fence_len(&source[range.clone()], '~').min(2)
            }
            Event::Text(_) if range.end > added_marks_from => {
                return (Event::Text(written(&range).into()), range);
            }
            Event::Text(_) => return (ev, range),
            Event::Start(_) => {
                text_from = range.start;
                return (ev, range);
            }
            _ => {
                text_from = range.end;
                return (ev, range);
            }
        };
        let (is_text, mark) = if let Event::Start(_) = ev {
            let mark = range.start..range.start + mark_len;
            let c = char::from(source.as_bytes()[mark.start]);
            let before = &source[text_from..mark.start];
            text_from += before.rfind(char::is_whitespace).unwrap_or(0);
            let is_text = is_mark_in_address(&source[text_from..mark.start], c);
            starts_in_address.push(is_text);
            (is_text, mark)
        } else {
            let is_text = starts_in_address.pop() == Some(true);
            (is_text, range.end - mark_len..range.end)
        };
        if is_text {
            return (Event::Text(written(&mark).into()), mark);
        }
        text_from = mark.end;
        (ev, range)
    })
}

const SCHEME: &str = "https://";

fn next_address_and_punctuation(text: &str) -> Option<Range<usize>> {
    text.match_indices(SCHEME).find_map(|(from, _)| {
        let before = text[..from].chars().next_back();
        let host = &text[from + SCHEME.len()..];
        let is_other_scheme = before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '+');
        if is_other_scheme || !host.starts_with(char::is_alphanumeric) {
            return None;
        }
        let mut open = vec![];
        let end = host.find(|c: char| {
            match c {
                '(' => open.push(')'),
                '[' => open.push(']'),
                '{' => open.push('}'),
                ')' | ']' | '}' => return open.pop() != Some(c),
                '<' | '>' | '"' | '`' | '|' => return true,
                _ => return c.is_whitespace() || c.is_control() || is_typographic(c),
            }
            false
        });
        Some(from..end.map_or(text.len(), |end| from + SCHEME.len() + end))
    })
}

fn is_typographic(c: char) -> bool {
    let is_dash_or_quote = matches!(c, '\u{ab}' | '\u{bb}' | '\u{2010}'..='\u{2027}');
    let is_east_asian = matches!(c,
        '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3011}' | '\u{3014}'..='\u{301f}'
        | '\u{ff01}'..='\u{ff0f}' | '\u{ff1a}'..='\u{ff20}' | '\u{ff3b}'..='\u{ff40}'
        | '\u{ff5b}'..='\u{ff64}');
    is_dash_or_quote || is_east_asian
}

fn is_mark_in_address(before: &str, mark: char) -> bool {
    #[cfg(test)]
    crate::derive::worked(|w| w.searched_for_address += before.len());
    let is_in_a_name = mark == '_';
    let begins_a_path_part = before.trim_end_matches(mark).ends_with('/');
    (is_in_a_name || begins_a_path_part) && ends_in_address(before)
}

fn ends_in_address(text: &str) -> bool {
    let mut rest = text;
    while let Some(address) = next_address_and_punctuation(rest) {
        rest = &rest[address.end..];
        if rest.is_empty() {
            return true;
        }
    }
    false
}

fn without_punctuation(address: &str) -> &str {
    address.trim_end_matches(|c| ".,:;!?'*~^\\([{".contains(c))
}

fn link_addresses(runs: &mut Vec<Inline>) {
    for mut style in std::mem::take(runs) {
        let text = std::mem::take(&mut style.text);
        let mut rest = text.as_str();
        if !style.code && style.link.is_none() {
            while let Some(found) = next_address_and_punctuation(rest) {
                let address = without_punctuation(&rest[found.clone()]);
                let mut before = style.clone();
                before.text = rest[..found.start].into();
                add_run(runs, before);
                let mut link = style.clone().link(address);
                link.text = address.into();
                add_run(runs, link);
                rest = &rest[found.start + address.len()..];
            }
        }
        style.text = rest.into();
        style.link = style.link.filter(|address| !address.is_empty());
        add_run(runs, style);
    }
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
    let Closed {
        text: closed,
        added_marks_from,
        fresh,
    } = close(text);
    let parser = Parser::new_ext(&closed, options());
    let defines = parser.reference_definitions().iter().next().is_some();
    let mut b = Builder::default();
    let mut depth = 0;
    let mut cut = Cut::default();
    // CommonMark: the next line can still make this one part of the block above it.
    let whole = text.rfind('\n').unwrap_or(0);
    for (ev, range) in events_with_whole_addresses(&closed, added_marks_from, parser) {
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
            Block::Paragraph(v) | Block::Heading { inlines: v, .. } => runs(v),
            Block::List { items, .. } => {
                items.iter_mut().for_each(|i| clean_and_link(&mut i.blocks));
            }
            Block::Quote(inner) => clean_and_link(inner),
            Block::CodeBlock { text, .. } => clean(text),
            Block::Table { header, rows } => {
                (rows.iter_mut().flatten().chain(header)).for_each(runs);
            }
            Block::Rule => {}
        }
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
            Block::Paragraph(v) | Block::Heading { inlines: v, .. } => push(out, v),
            Block::List { items, .. } => items.iter().for_each(|i| flatten(&i.blocks, out)),
            Block::Quote(inner) => flatten(inner, out),
            Block::CodeBlock { .. } | Block::Rule | Block::Table { .. } => {}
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
    in_head: bool,
    header: Row,
    rows: Vec<Row>,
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
    bold: u32,
    italic: u32,
    strike: u32,
    link: Vec<String>,
    code: Option<OpenCode>,
    table: Option<OpenTable>,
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
            Event::SoftBreak if self.in_heading => self.push_text(" ", false),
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
            Tag::Table(_) => {
                self.flush();
                self.table = Some(OpenTable::default());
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
                    let row = if t.in_head { &mut t.header } else { &mut t.row };
                    row.push(cell);
                }
            }
            TagEnd::TableHead => self.in_head(false),
            TagEnd::TableRow => {
                if let Some(t) = &mut self.table {
                    t.rows.push(std::mem::take(&mut t.row));
                }
            }
            TagEnd::Table => {
                if let Some(OpenTable { header, rows, .. }) = self.table.take() {
                    self.push_block(Block::Table { header, rows });
                }
            }
            _ => {}
        }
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
    added_marks_from: usize,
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
            added_marks_from: s.len(),
            text: s,
            fresh,
        };
    }
    let (head, para) = text.split_at(tail.min(text.len()));
    let para = without_open_link(para);
    let (para, written) = close_inline(&para);
    Closed {
        text: format!("{head}{para}"),
        added_marks_from: head.len() + written,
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

fn close_inline(p: &str) -> (String, usize) {
    let cs: Vec<char> = p.chars().collect();
    let n = cs.len();
    let mut stack: Vec<(char, usize)> = vec![];
    let mut code: Option<usize> = None;
    let mut cut = n;
    let mut text_from = 0;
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
            if c.is_whitespace() {
                text_from = i;
            }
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
            let begins_a_word =
                next.is_some_and(char::is_alphanumeric) && (c == '_' || prev == Some('/'));
            let can_close = prev.is_some_and(|p| !p.is_whitespace()) && !begins_a_word;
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
            let is_open = stack.iter().any(|s| s.0 == c);
            if at_end && (is_open || !can_close) {
                cut = i;
                break;
            }
            let mut closed_any = false;
            if can_close {
                for w in &widths {
                    let nearest = stack.iter().rposition(|s| s.0 == c);
                    if let Some(at) = nearest.filter(|at| stack[*at].1 == *w) {
                        stack.truncate(at);
                        closed_any = true;
                        text_from = j;
                    }
                }
            }
            let before = || String::from_iter(&cs[text_from..i]);
            if can_open && !closed_any && (is_open || !is_mark_in_address(&before(), c)) {
                stack.extend(widths.iter().map(|w| (c, *w)));
                text_from = j;
            }
        }
        i = j;
    }
    let mut out: String = cs[..cut].iter().collect();
    let open = code.is_some() || !stack.is_empty();
    if open {
        out.truncate(out.trim_end().len());
    }
    let written = out.len();
    if let Some(w) = code {
        out.extend(std::iter::repeat_n('`', w));
    }
    for (c, w) in stack.iter().rev() {
        out.extend(std::iter::repeat_n(*c, *w));
    }
    (out, written)
}

#[cfg(test)]
mod tests;
