use super::{Inline, add_run, fence_len, options};
use pulldown_cmark::{CowStr, Event, LinkType, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::ops::Range;

const SCHEME: &str = "https://";
const HIDDEN_MARK: char = '\u{7f}';

struct AddressMark {
    run: Range<usize>,
    own_len: usize,
    is_last: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum InCode {
    Hide,
    Keep,
}

pub(super) fn hide_address_marks(text: &str, written_len: usize, in_code: InCode) -> Cow<'_, str> {
    let written = &text[..written_len];
    let mut marks = vec![];
    let mut from = 0;
    while let Some(found) = next_address_and_punctuation(&written[from..]) {
        from = add_marks_of_address(written, from + found.start..from + found.end, &mut marks);
    }
    if marks.is_empty() {
        return text.into();
    }
    let all_hidden = with_hidden(text, marks.iter().map(|mark| mark.run.clone()));
    let mut around = AroundAddresses::read(&all_hidden);
    let of_addresses = marks.into_iter().filter_map(
        |AddressMark {
             run,
             own_len,
             is_last,
         }| {
            let own = run.start..run.start + own_len;
            let Some(block) = around.block_of_text_at(run.start) else {
                let is_hidden = in_code == InCode::Hide && around.is_in_code(run.start);
                return is_hidden.then_some(own);
            };
            if is_last {
                if around.take_open_mark(text, &run, block) {
                    return None;
                }
                around.take_open_mark(text, &(own.end..run.end), block);
            }
            Some(own)
        },
    );
    with_hidden(text, of_addresses).into()
}

fn with_hidden(text: &str, marks: impl Iterator<Item = Range<usize>>) -> String {
    let mut hidden = String::with_capacity(text.len());
    for mark in marks {
        hidden.push_str(&text[hidden.len()..mark.start]);
        hidden.extend(std::iter::repeat_n(HIDDEN_MARK, mark.len()));
    }
    hidden.push_str(&text[hidden.len()..]);
    hidden
}

fn add_marks_of_address(
    written: &str,
    address: Range<usize>,
    marks: &mut Vec<AddressMark>,
) -> usize {
    let text = &written[..address.end];
    let mut add = |run, own_len, is_last| {
        marks.push(AddressMark {
            run,
            own_len,
            is_last,
        });
    };
    let mut open: Vec<(char, usize)> = vec![];
    let mut next = address.start;
    while let Some(found) = text[next..].find(['*', '_', '~']) {
        let start = next + found;
        let c = char::from(text.as_bytes()[start]);
        let len = fence_len(&text[start..], c);
        next = start + len;
        let before = text[..start].chars().next_back();
        if before == Some('\\') {
            continue;
        }
        let rest = text[next..].trim_start_matches(is_punctuation_at_an_end);
        let is_last = rest.is_empty() || rest.starts_with(['*', '~']);
        let begins_a_part = match c {
            '_' => text[next..].starts_with(char::is_alphanumeric),
            _ => matches!(before, Some('/' | '=')) && !is_last,
        };
        if begins_a_part {
            if !before.is_some_and(char::is_alphanumeric) {
                open.push((c, len));
            }
            add(start..next, len, false);
            continue;
        }
        let partner = open.iter().rposition(|(o, n)| *o == c && *n <= len);
        let closes = partner.map_or(0, |partner| open[partner].1);
        open.truncate(partner.unwrap_or(open.len()));
        if !is_last && (c == '_' || closes == len) {
            add(start..next, len, false);
            continue;
        }
        if closes > 0 {
            add(start..next, closes, true);
        }
        return next;
    }
    address.end
}

struct Text {
    at: Range<usize>,
    block: usize,
}

struct AroundAddresses {
    texts: Vec<Text>,
    codes: Vec<Range<usize>>,
    unpaired_marks: Vec<Text>,
}

impl AroundAddresses {
    fn read(hidden: &str) -> Self {
        let mut around = AroundAddresses {
            texts: vec![],
            codes: vec![],
            unpaired_marks: vec![],
        };
        let mut block = 0;
        let mut in_autolink = false;
        for (ev, at) in Parser::new_ext(hidden, options()).into_offset_iter() {
            match ev {
                Event::Text(_) if !in_autolink => {
                    around.add_unpaired_marks(hidden, at.clone(), block);
                    around.texts.push(Text { at, block });
                }
                Event::Code(_) => around.codes.push(at),
                Event::Start(Tag::Link { link_type, .. }) => {
                    in_autolink = link_type == LinkType::Autolink;
                }
                Event::End(TagEnd::Link) => in_autolink = false,
                Event::Start(
                    Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Image { .. },
                )
                | Event::End(
                    TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Image,
                ) => {}
                Event::Start(_) | Event::End(_) => block += 1,
                _ => {}
            }
        }
        around
    }

    fn add_unpaired_marks(&mut self, hidden: &str, text: Range<usize>, block: usize) {
        let bytes = hidden.as_bytes();
        for at in text.filter(|at| matches!(bytes[*at], b'*' | b'_' | b'~')) {
            if hidden[..at].ends_with('\\') {
                continue;
            }
            match self.unpaired_marks.last_mut() {
                Some(last) if last.at.end == at && bytes[last.at.start] == bytes[at] => {
                    last.at.end += 1;
                }
                _ => self.unpaired_marks.push(Text {
                    at: at..at + 1,
                    block,
                }),
            }
        }
    }

    fn block_of_text_at(&self, byte: usize) -> Option<usize> {
        let after = self.texts.partition_point(|t| t.at.start <= byte);
        let last = self.texts[..after].last();
        last.filter(|t| t.at.contains(&byte)).map(|t| t.block)
    }

    fn is_in_code(&self, byte: usize) -> bool {
        let after = self.codes.partition_point(|code| code.start <= byte);
        let last = self.codes[..after].last();
        last.is_some_and(|code| code.contains(&byte))
    }

    fn take_open_mark(&mut self, text: &str, like: &Range<usize>, block: usize) -> bool {
        let opens = |open: &Range<usize>| {
            text[open.clone()] == text[like.clone()]
                && !text[..open.start].ends_with(char::is_alphanumeric)
                && !text[open.end..].starts_with(char::is_whitespace)
        };
        let after = (self.unpaired_marks).partition_point(|t| t.at.start < like.start);
        let partner = (0..after)
            .rev()
            .take_while(|i| self.unpaired_marks[*i].block == block)
            .find(|i| opens(&self.unpaired_marks[*i].at));
        if let Some(partner) = partner {
            self.unpaired_marks.drain(partner..after);
        }
        partner.is_some()
    }
}

pub(super) fn events_with_address_marks<'a>(
    written: &'a str,
    for_parser: &'a str,
    parser: Parser<'a>,
) -> impl Iterator<Item = (Event<'a>, Range<usize>)> {
    parser.into_offset_iter().map(move |(ev, range)| {
        let was_added_to_close = range.start >= written.len();
        let marks = || {
            let hidden = for_parser[range.clone()].match_indices(HIDDEN_MARK);
            hidden.map(|(at, _)| char::from(written.as_bytes()[range.start + at]))
        };
        let ev = match ev {
            Event::Text(_) if was_added_to_close => Event::Text("".into()),
            Event::Text(t) => Event::Text(with_marks(t, marks())),
            ev => ev,
        };
        (ev, range)
    })
}

fn with_marks(text: CowStr<'_>, mut marks: impl Iterator<Item = char>) -> CowStr<'_> {
    if !text.contains(HIDDEN_MARK) {
        return text;
    }
    let restored = text.chars().filter_map(|c| match c {
        HIDDEN_MARK => marks.next(),
        c => Some(c),
    });
    restored.collect::<String>().into()
}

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
        let len = SCHEME.len() + end.unwrap_or(host.len());
        #[cfg(any(test, feature = "test-support"))]
        crate::derive::worked(|w| w.searched_for_address += len);
        Some(from..from + len)
    })
}

fn is_typographic(c: char) -> bool {
    let is_dash_or_quote = matches!(c, '\u{ab}' | '\u{bb}' | '\u{2014}'..='\u{2027}');
    let is_east_asian = matches!(c,
        '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3011}' | '\u{3014}'..='\u{301f}'
        | '\u{ff01}'..='\u{ff0f}' | '\u{ff1a}'..='\u{ff20}' | '\u{ff3b}'..='\u{ff40}'
        | '\u{ff5b}'..='\u{ff64}');
    is_dash_or_quote || is_east_asian
}

fn without_punctuation(address: &str) -> &str {
    address.trim_end_matches(|c| is_punctuation_at_an_end(c) || "*~^\\([{".contains(c))
}

fn is_punctuation_at_an_end(c: char) -> bool {
    matches!(
        c,
        '.' | ',' | ':' | ';' | '!' | '?' | '\'' | '\u{2010}'..='\u{2013}'
    )
}

pub(super) fn ends_in_address(text: &str) -> bool {
    let mut rest = text.rsplit(char::is_whitespace).next().unwrap_or(text);
    while let Some(found) = next_address_and_punctuation(rest) {
        rest = &rest[found.end..];
        if rest.is_empty() {
            return true;
        }
    }
    false
}

pub(super) fn link_addresses(runs: &mut Vec<Inline>) {
    let needs_work = |run: &Inline| {
        run.text.is_empty() || run.text.contains(SCHEME) || run.link.as_deref() == Some("")
    };
    if !runs.iter().any(needs_work) {
        return;
    }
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
