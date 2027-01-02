use super::addresses::{InCode, events_with_address_marks, hide_address_marks};
use super::containers::{Container, marks_len};
use super::{Block, Builder, Head, Inline, Place, fence_len, head_of_file, options};
use crate::terminal_text::each_shown;
use clerse_theme::sprig::Piece;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::ops::Range;

pub fn texts(blocks: &[Block]) -> Vec<Vec<&str>> {
    fn walk<'a>(blocks: &'a [Block], out: &mut Vec<Vec<&'a str>>) {
        let runs = |v: &'a Vec<Inline>| v.iter().map(|i| i.text.as_str()).collect();
        for b in blocks {
            match b {
                Block::FileHead(v) | Block::Paragraph(v) | Block::Heading { inlines: v, .. } => {
                    out.push(runs(v));
                }
                Block::List { items, .. } => items.iter().for_each(|i| walk(&i.blocks, out)),
                Block::CodeBlock { text, .. }
                | Block::Formula(text)
                | Block::Sprig(Piece { source: text, .. }) => out.push(vec![text]),
                Block::Quote(inner) => walk(inner, out),
                Block::Table(t) => {
                    out.extend(t.header.iter().chain(t.rows.iter().flatten()).map(runs));
                }
                Block::Rule => {}
            }
        }
    }
    let mut out = vec![];
    walk(blocks, &mut out);
    out
}

struct Letter {
    at: Place,
    len: usize,
    source: Range<usize>,
}

pub struct Places<'a> {
    source: &'a str,
    letters: Vec<Letter>,
}

impl<'a> Places<'a> {
    pub fn read(source: &'a str) -> Self {
        Self::read_below(None, source)
    }

    pub(super) fn read_file(source: &'a str) -> Self {
        Self::read_below(head_of_file(source), source)
    }

    fn read_below(head: Option<Head>, source: &'a str) -> Self {
        let mut b = Builder::default();
        let mut written = vec![];
        let mut body_at = 0;
        if let Some(head) = head {
            b.push_block(head.block(source));
            written = chars_without_marks(&source[head.lines.clone()], head.lines.start, &[]);
            body_at = head.end;
        }
        let body = &source[body_at..];
        let mut empty_texts = vec![];
        let mut containers = vec![];
        let for_parser = hide_address_marks(body, body.len(), InCode::Keep);
        let parser = Parser::new_ext(&for_parser, options());
        for (ev, in_body) in events_with_address_marks(body, &for_parser, parser) {
            let range = body_at + in_body.start..body_at + in_body.end;
            let from = range.start;
            let piece = &source[range.clone()];
            let mark = b.mark_to_write(&ev);
            if let Some(mark) = &mark {
                written.extend(mark.chars().map(|_| from..from));
            }
            match &ev {
                Event::Start(Tag::BlockQuote(_)) => containers.push(Container::Quote),
                Event::Start(Tag::Item) => containers.push(Container::item(source, range)),
                Event::End(TagEnd::BlockQuote(_) | TagEnd::Item) => {
                    containers.pop();
                }
                Event::End(TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::TableCell)
                    if b.open_text_is_empty() =>
                {
                    empty_texts.push(end_of_own_line(source, range));
                }
                Event::Text(t) if piece.is_empty() => {
                    written.extend(indentation_before(&source[..from], t.len()));
                }
                Event::Text(t) if **t != *piece => {
                    let entity = from..from + piece.trim_end().len();
                    written.extend(parts_of_entity(t.chars().count(), entity));
                }
                Event::InlineHtml(t) if **t != *piece => {
                    written.extend(chars_without_marks(piece, from, &containers));
                }
                Event::Text(_) | Event::Html(_) | Event::InlineHtml(_) => {
                    written.extend(chars_without_marks(piece, from, &[]));
                }
                Event::Code(t) => {
                    let mut code = chars_of_code(piece, from, &containers);
                    if b.table.is_some() {
                        code = without_escapes_of_pipes(source, code);
                    }
                    written.extend(without_lost_blanks(code, t.chars().count()));
                }
                Event::SoftBreak | Event::HardBreak => {
                    let line_end = piece.find(['\r', '\n']).unwrap_or(0);
                    written.push(range.start + line_end..range.end);
                }
                _ => {}
            }
            b.event(ev);
        }
        if let Some(shown) = b.show_source_if_blank(source) {
            written = chars_without_marks(&source[shown.clone()], shown.start, &[]);
            empty_texts.clear();
        }
        Places {
            source,
            letters: letters(&b.close(), &written, empty_texts),
        }
    }

    pub fn byte(&self, place: Place) -> usize {
        let of_text = |text| self.letters.iter().filter(move |l| l.at.text == text);
        let inside = of_text(place.text)
            .find(|l| (l.at.at..l.at.at + l.len).contains(&place.at))
            .map(|l| l.source.start);
        let nearest = || of_text(place.text).next_back().or(self.letters.last());
        inside
            .or_else(|| nearest().map(|l| l.source.end))
            .unwrap_or(0)
    }

    pub fn place(&self, byte: usize) -> Option<Place> {
        let byte = byte.min(self.source.len());
        let letters = || self.letters.iter();
        if let Some(l) = letters().rfind(|l| l.source.contains(&byte)) {
            return Some(l.at);
        }
        let gap = |between: Range<usize>| {
            let between = &self.source.as_bytes()[between];
            let lines = between.iter().filter(|b| **b == b'\n').count();
            (lines, between.len())
        };
        let before = letters()
            .filter(|l| l.source.end <= byte)
            .max_by_key(|l| l.source.end)
            .map(|l| {
                let Place { text, at } = l.at;
                (
                    gap(l.source.end..byte),
                    Place {
                        text,
                        at: at + l.len,
                    },
                )
            });
        let after = letters()
            .filter(|l| l.source.start > byte)
            .min_by_key(|l| l.source.start)
            .map(|l| (gap(byte..l.source.start), l.at));
        let nearest = before.into_iter().chain(after).min_by_key(|(gap, _)| *gap);
        nearest.map(|(_, place)| place)
    }
}

fn letters(blocks: &[Block], written: &[Range<usize>], empty_texts: Vec<usize>) -> Vec<Letter> {
    let mut letters = vec![];
    let mut written = written.iter();
    let mut empty_texts = empty_texts.into_iter();
    for (text, runs) in texts(blocks).into_iter().enumerate() {
        let start = Place { text, at: 0 };
        let mut end = start;
        let first = written.as_slice().first().map(|r| r.start);
        for run in &runs {
            let sources: Vec<_> = written.by_ref().take(run.chars().count()).collect();
            each_shown(run, |nth, c| {
                letters.push(Letter {
                    at: end,
                    len: c.len_utf8(),
                    source: sources[nth].clone(),
                });
                end.at += c.len_utf8();
            });
        }
        if end == start {
            let is_empty = runs.iter().all(|r| r.is_empty());
            let byte = if is_empty { empty_texts.next() } else { first };
            letters.extend(byte.map(|byte| Letter {
                at: start,
                len: 0,
                source: byte..byte,
            }));
        }
    }
    letters
}

fn end_of_own_line(source: &str, empty_text: Range<usize>) -> usize {
    const LINE_END: [char; 2] = ['\r', '\n'];
    let is_cell_missing_in_its_row = empty_text.is_empty();
    if is_cell_missing_in_its_row {
        return source[..empty_text.start].trim_end_matches(LINE_END).len();
    }
    let piece = &source[empty_text.clone()];
    empty_text.start + piece.find(LINE_END).unwrap_or(piece.len())
}

fn chars_without_marks(piece: &str, from: usize, containers: &[Container]) -> Vec<Range<usize>> {
    let mut found = vec![];
    let mut at = 0;
    while let Some(c) = piece[at..].chars().next() {
        let end = at + c.len_utf8();
        found.push(from + at..from + end);
        at = end;
        if matches!(c, '\r' | '\n') {
            at += marks_len(containers, &piece[at..]);
        }
    }
    found
}

fn chars_of_code(piece: &str, from: usize, containers: &[Container]) -> Vec<Range<usize>> {
    let ticks = fence_len(piece, '`');
    let without_tab_of_heading_end = piece.trim_end();
    let code = &piece[ticks..without_tab_of_heading_end.len() - ticks];
    chars_without_marks(code, from + ticks, containers)
}

fn without_escapes_of_pipes(source: &str, mut code: Vec<Range<usize>>) -> Vec<Range<usize>> {
    code.retain(|c| !source[c.start..].starts_with("\\|"));
    code
}

fn without_lost_blanks(mut code: Vec<Range<usize>>, shown: usize) -> Vec<Range<usize>> {
    let has_lost_one_at_each_end = code.len() == shown + 2;
    if has_lost_one_at_each_end {
        code.pop();
        code.remove(0);
    }
    code
}

fn indentation_before(source: &str, count: usize) -> Vec<Range<usize>> {
    let mut end = source.len();
    let mut found = vec![];
    for _ in 0..count {
        found.push(end.saturating_sub(1)..end);
        if source[..end].ends_with(' ') {
            end -= 1;
        }
    }
    found.reverse();
    found
}

fn parts_of_entity(count: usize, entity: Range<usize>) -> impl Iterator<Item = Range<usize>> {
    (1..=count).map(move |nth| {
        let start = entity.start + nth - 1;
        start..if nth == count { entity.end } else { start + 1 }
    })
}
