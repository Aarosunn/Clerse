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
    let mut masked = String::with_capacity(text.len() + 1);
    let mut done = 0;
    for (from, quotes) in openings(text) {
        if from < done {
            continue;
        }
        let Some((to, formula)) = read(text, from, quotes, streaming) else {
            continue;
        };
        found.push_back(formula);
        masked.push_str(&text[done..from]);
        masked.push_str("# ");
        masked.extend(repeat_n(MASK, (to - from).saturating_sub(2).max(1)));
        done = to;
    }
    masked.push_str(&text[done..]);
    (masked.into(), found)
}

fn openings(text: &str) -> Vec<(usize, usize)> {
    let mut found = vec![];
    let (mut quotes, mut starts_line) = (0, false);
    for (ev, range) in Parser::new_ext(text, options()).into_offset_iter() {
        if starts_line && matches!(ev, Event::Text(_)) {
            let escaped = text[..range.start].ends_with('\\');
            let from = range.start - usize::from(escaped);
            if signs_at(&text[from..]).is_some() {
                found.push((from, quotes));
            }
        }
        starts_line = match ev {
            Event::Start(Tag::Paragraph | Tag::Item) | Event::SoftBreak | Event::HardBreak => true,
            Event::Start(Tag::Heading { .. }) => !text[range.start..].starts_with('#'),
            _ => false,
        };
        match ev {
            Event::Start(Tag::BlockQuote(_)) => quotes += 1,
            Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
            _ => {}
        }
    }
    found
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
            to += line.len() - own.len() + end;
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
