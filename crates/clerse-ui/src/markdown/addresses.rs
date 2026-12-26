use super::{Inline, add_run, fence_len, options};
use pulldown_cmark::{CowStr, Event, LinkType, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::ops::Range;

const SCHEME: &str = "https://";
const HIDDEN_MARK: char = '\u{7f}';

struct AddressMark {
    at: Range<usize>,
    may_close_one_before_the_address: bool,
}

pub(super) fn hide_address_marks(written: &str) -> Cow<'_, str> {
    let mut marks = vec![];
    let mut from = 0;
    while let Some(found) = next_address_and_punctuation(&written[from..]) {
        from = add_marks_of_address(written, from + found.start..from + found.end, &mut marks);
    }
    if marks.is_empty() {
        return written.into();
    }
    let mut around = AroundAddresses::read(&with_hidden(written, &marks));
    marks.retain(|mark| match around.block_of_text_at(&mark.at) {
        Some(block) if mark.may_close_one_before_the_address => {
            !around.closes(written, &mark.at, block)
        }
        block => block.is_some(),
    });
    with_hidden(written, &marks).into()
}

fn with_hidden(written: &str, marks: &[AddressMark]) -> String {
    let mut hidden = String::with_capacity(written.len());
    for AddressMark { at, .. } in marks {
        hidden.push_str(&written[hidden.len()..at.start]);
        hidden.extend(std::iter::repeat_n(HIDDEN_MARK, at.len()));
    }
    hidden.push_str(&written[hidden.len()..]);
    hidden
}

fn add_marks_of_address(
    written: &str,
    address: Range<usize>,
    marks: &mut Vec<AddressMark>,
) -> usize {
    let text = &written[..address.end];
    let mut add = |at, may_close_one_before_the_address| {
        marks.push(AddressMark {
            at,
            may_close_one_before_the_address,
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
        let begins_a_word = text[next..].starts_with(char::is_alphanumeric);
        let is_in_a_word = begins_a_word && before.is_some_and(char::is_alphanumeric);
        if begins_a_word && (c == '_' || before == Some('/')) {
            if !is_in_a_word {
                open.push((c, len));
            }
            add(start..next, false);
            continue;
        }
        let partner = open.iter().rposition(|(o, n)| *o == c && *n <= len);
        let closes = partner.map_or(0, |partner| open[partner].1);
        open.truncate(partner.unwrap_or(open.len()));
        let rest = text[next..].trim_start_matches(['.', ',', ':', ';', '!', '?', '\'']);
        let is_last = rest.is_empty() || rest.starts_with(['*', '~']);
        if !is_last && (c == '_' || closes == len) {
            add(start..next, false);
            continue;
        }
        if closes > 0 {
            add(start..start + closes, closes == len);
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
    unpaired_marks: Vec<Text>,
}

impl AroundAddresses {
    fn read(hidden: &str) -> Self {
        let mut around = AroundAddresses {
            texts: vec![],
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

    fn block_of_text_at(&self, mark: &Range<usize>) -> Option<usize> {
        let after = self.texts.partition_point(|t| t.at.start <= mark.start);
        let last = self.texts[..after].last();
        last.filter(|t| t.at.contains(&mark.start)).map(|t| t.block)
    }

    fn closes(&mut self, written: &str, mark: &Range<usize>, block: usize) -> bool {
        let opens = |open: &Range<usize>| {
            written[open.clone()] == written[mark.clone()]
                && !written[..open.start].ends_with(char::is_alphanumeric)
                && !written[open.end..].starts_with(char::is_whitespace)
        };
        let after = (self.unpaired_marks).partition_point(|t| t.at.start < mark.start);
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
            Event::Code(t) => Event::Code(with_marks(t, marks())),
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
        #[cfg(test)]
        crate::derive::worked(|w| w.searched_for_address += len);
        Some(from..from + len)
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

fn without_punctuation(address: &str) -> &str {
    address.trim_end_matches(|c| ".,:;!?'*~^\\([{".contains(c))
}

pub(super) fn link_addresses(runs: &mut Vec<Inline>) {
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
