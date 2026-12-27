use super::options;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::collections::VecDeque;
use std::iter::repeat_n;

pub(super) const MASK: char = '\u{1}';

#[derive(Debug, PartialEq)]
pub(super) enum Found {
    Formula(String),
    Unfinished(String),
}

/// Puts a heading of the same length in the place of each formula on lines of its own, so that
/// Markdown leaves its signs alone and every byte behind it stays where it was.
pub(super) fn set_apart(text: &str, streaming: bool) -> (Cow<'_, str>, VecDeque<Found>) {
    let mut found = VecDeque::new();
    let has_sign = text.contains("$$") || text.contains("\\[");
    if !has_sign || text.contains(MASK) {
        return (text.into(), found);
    }
    let mut masked = text.to_owned();
    let mut done = 0;
    let mut block = 0;
    while let Some(next) = next_in(text, &masked, block, done, streaming) {
        let len = next.to - next.from;
        let mask = "# "
            .chars()
            .chain(repeat_n(MASK, len.saturating_sub(2).max(1)));
        masked.replace_range(next.from..next.to, &mask.collect::<String>());
        if ends_in_heading(&masked[next.block..next.from + len.max(3)]) {
            found.push_back(next.formula);
        } else {
            masked.replace_range(next.from.., &text[next.from..]);
        }
        block = next.block;
        done = next.to;
    }
    (masked.into(), found)
}

fn ends_in_heading(text: &str) -> bool {
    let mut in_heading = false;
    let events = Parser::new_ext(text, options()).into_offset_iter();
    events.into_iter().any(|(ev, range)| {
        match ev {
            Event::Start(Tag::Heading { .. }) => in_heading = true,
            Event::End(TagEnd::Heading(_)) => in_heading = false,
            _ => {}
        }
        in_heading && matches!(ev, Event::Text(_)) && range.end == text.len()
    })
}

struct Next {
    block: usize,
    from: usize,
    to: usize,
    formula: Found,
}

fn next_in(text: &str, masked: &str, start: usize, done: usize, streaming: bool) -> Option<Next> {
    let (mut depth, mut block) = (0, start);
    let (mut quotes, mut starts_line) = (0, false);
    for (ev, range) in Parser::new_ext(&masked[start..], options()).into_offset_iter() {
        let at = start + range.start;
        if starts_line && matches!(ev, Event::Text(_)) {
            let from = at - usize::from(masked[..at].ends_with('\\'));
            let read = (from >= done).then(|| read(text, from, quotes, streaming));
            if let Some((to, formula)) = read.flatten() {
                return Some(Next {
                    block,
                    from,
                    to,
                    formula,
                });
            }
        }
        starts_line = match ev {
            Event::Start(Tag::Paragraph | Tag::Item) | Event::SoftBreak | Event::HardBreak => true,
            Event::Start(Tag::Heading { .. }) => !masked[at..].starts_with('#'),
            _ => false,
        };
        match ev {
            Event::Start(tag) => {
                if depth == 0 {
                    block = at;
                }
                depth += 1;
                quotes += usize::from(matches!(tag, Tag::BlockQuote(_)));
            }
            Event::End(tag) => {
                depth -= 1;
                quotes -= usize::from(matches!(tag, TagEnd::BlockQuote(_)));
            }
            _ => {}
        }
    }
    None
}

fn signs_at(text: &str) -> Option<&'static str> {
    [("$$", "$$"), ("\\[", "\\]")]
        .into_iter()
        .find_map(|(open, close)| text.starts_with(open).then_some(close))
}

fn read(text: &str, from: usize, quotes: usize, streaming: bool) -> Option<(usize, Found)> {
    let close = signs_at(&text[from..])?;
    let column = from - text[..from].rfind('\n').map_or(0, |at| at + 1);
    let mut source = String::new();
    let mut to = from;
    for line in text[from..].split_inclusive('\n') {
        let own = match source.is_empty() {
            true => line,
            false => without_marks(line, quotes, column),
        };
        if own.trim().is_empty() {
            return None;
        }
        let inner = if source.is_empty() { 2 } else { 0 };
        if let Some(at) = find(&own[inner..], close) {
            let end = inner + at + close.len();
            source.push_str(&own[..end]);
            let has_code = !source[2..source.len() - 2].trim().is_empty();
            let is_alone = own[end..].trim().is_empty();
            to += line.trim_end_matches(['\n', '\r']).len();
            return (has_code && is_alone).then_some((to, Found::Formula(source)));
        }
        source.push_str(own);
        to += line.len();
    }
    source.truncate(source.trim_end().len());
    streaming.then_some((to, Found::Unfinished(source)))
}

fn without_marks(line: &str, quotes: usize, column: usize) -> &str {
    let mut own = line;
    for _ in 0..quotes {
        let Some(inner) = own.trim_start_matches(' ').strip_prefix('>') else {
            break;
        };
        own = inner;
    }
    let left = column.saturating_sub(line.len() - own.len());
    let blanks = own.bytes().take(left).take_while(|b| *b == b' ').count();
    &own[blanks..]
}

fn find(code: &str, sign: &str) -> Option<usize> {
    let mut chars = code.char_indices();
    while let Some((at, c)) = chars.next() {
        if code[at..].starts_with(sign) {
            return Some(at);
        }
        if c == '\\' {
            chars.next();
        }
    }
    None
}

#[cfg(test)]
mod tests;
