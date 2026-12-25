use super::{Block, Builder, Inline, fence_len, options};
use crate::terminal_text::each_shown;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::ops::Range;

const PIPE_IN_A_TABLE: &str = "\\|";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub text: usize,
    pub at: usize,
}

pub fn texts(blocks: &[Block]) -> Vec<Vec<&str>> {
    fn walk<'a>(blocks: &'a [Block], out: &mut Vec<Vec<&'a str>>) {
        let runs = |v: &'a Vec<Inline>| v.iter().map(|i| i.text.as_str()).collect();
        for b in blocks {
            match b {
                Block::Paragraph(v) | Block::Heading { inlines: v, .. } => out.push(runs(v)),
                Block::List { items, .. } => items.iter().for_each(|i| walk(&i.blocks, out)),
                Block::CodeBlock { text, .. } => out.push(vec![text]),
                Block::Quote(inner) => walk(inner, out),
                Block::Table { header, rows } => {
                    out.extend(header.iter().chain(rows.iter().flatten()).map(runs));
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
    checkboxes: Vec<usize>,
}

impl<'a> Places<'a> {
    pub fn read(source: &'a str) -> Self {
        let mut b = Builder::default();
        let mut written = vec![];
        let mut empty_texts = vec![];
        let mut checkboxes = vec![];
        let (mut quotes, mut text_began) = (0, 0);
        for (ev, range) in Parser::new_ext(source, options()).into_offset_iter() {
            let piece = &source[range.clone()];
            match &ev {
                Event::Start(Tag::BlockQuote(_)) => quotes += 1,
                Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
                Event::Start(Tag::Heading { .. } | Tag::CodeBlock(_) | Tag::TableCell) => {
                    text_began = written.len();
                }
                Event::End(TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::TableCell)
                    if text_began == written.len() =>
                {
                    let first_line = piece.find(['\r', '\n']).unwrap_or(piece.len());
                    empty_texts.push(range.start + first_line);
                }
                Event::Text(t) | Event::Code(t) | Event::Html(t) | Event::InlineHtml(t) => {
                    written.extend(match piece {
                        "" => indentation_before(&source[..range.start], t.len()),
                        _ => sources_of(t, piece, range.start, quotes),
                    });
                }
                Event::SoftBreak | Event::HardBreak => {
                    let line_end = piece.find(['\r', '\n']).unwrap_or(0);
                    written.push(range.start + line_end..range.end);
                }
                Event::TaskListMarker(_) => {
                    checkboxes.extend(piece.find('[').map(|open| range.start + open + 1));
                }
                _ => {}
            }
            b.event(ev);
        }
        Places {
            source,
            letters: letters(&b.close(), &written, empty_texts),
            checkboxes,
        }
    }

    pub fn checkboxes(&self) -> &[usize] {
        &self.checkboxes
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

fn sources_of(shown: &str, piece: &str, from: usize, quotes: usize) -> Vec<Range<usize>> {
    if shown == piece {
        let chars = shown.char_indices();
        return chars
            .map(|(i, c)| from + i..from + i + c.len_utf8())
            .collect();
    }
    let ticks = fence_len(piece, '`');
    let without_tab_of_heading_end = piece.trim_end();
    let end = without_tab_of_heading_end.len() - ticks;
    let code = piece.get(ticks..end).unwrap_or_default();
    let with_the_blank_code_loses_at_each_end = || {
        let mut found = find_in_code(&format!(" {shown} "), code, from + ticks, quotes)?;
        found.pop();
        Some(found.split_off(1))
    };
    find_in_code(shown, code, from + ticks, quotes)
        .or_else(with_the_blank_code_loses_at_each_end)
        .unwrap_or_else(|| parts_of_entity(shown.chars().count(), piece, from))
}

fn find_in_code(shown: &str, piece: &str, from: usize, quotes: usize) -> Option<Vec<Range<usize>>> {
    let mut ways = vec![(vec![], shown)];
    let mut line_start = 0;
    for line in piece.split_inclusive(['\r', '\n']) {
        let quotes = if line_start == 0 { 0 } else { quotes };
        let line_end = line_start + line.len();
        let mut longer: Vec<(Vec<_>, &str)> = vec![];
        for (found, left) in &ways {
            for quotes in (0..=quotes).rev() {
                if let Some(line) = without_quote_marks(line, quotes, left)
                    && let Some((more, rest)) =
                        find_in_line(left, line, from + line_end - line.len())
                    && longer.iter().all(|(_, other)| other.len() != rest.len())
                {
                    longer.push(([&found[..], &more].concat(), rest));
                }
            }
        }
        ways = longer;
        line_start = line_end;
    }
    let whole = ways.into_iter().find(|(_, left)| left.is_empty());
    whole.map(|(found, _)| found)
}

fn without_quote_marks<'a>(line: &'a str, quotes: usize, shown: &str) -> Option<&'a str> {
    const BLANKS: [char; 2] = [' ', '\t'];
    let blanks = |s: &str| s.len() - s.trim_start_matches(BLANKS).len();
    let line = (0..quotes).try_fold(line, |line, _| {
        line.trim_start_matches(BLANKS).strip_prefix('>')
    })?;
    Some(&line[blanks(line).saturating_sub(blanks(shown))..])
}

fn find_in_line<'a>(
    shown: &'a str,
    line: &str,
    from: usize,
) -> Option<(Vec<Range<usize>>, &'a str)> {
    let mut found = vec![];
    let mut left = shown;
    for (i, c) in line.char_indices() {
        let next = left.chars().next()?;
        if next == '|' && line[i..].starts_with(PIPE_IN_A_TABLE) {
            continue;
        }
        if next != c && !(next == ' ' && matches!(c, '\r' | '\n')) {
            return None;
        }
        found.push(from + i..from + i + c.len_utf8());
        left = &left[next.len_utf8()..];
    }
    Some((found, left))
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

fn parts_of_entity(count: usize, entity: &str, from: usize) -> Vec<Range<usize>> {
    let end = from + entity.len();
    (1..=count)
        .map(|nth| (from + nth - 1).min(end - 1)..if nth == count { end } else { from + nth })
        .collect()
}
