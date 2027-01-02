use super::options;
use clerse_theme::sprig::{self, Piece};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::iter::repeat_n;

pub(super) const MASK: char = '\u{1}';
const LEAST_READ: usize = 2048;

#[derive(Debug, PartialEq)]
pub(super) enum Found {
    Formula(String),
    Piece(Piece),
    Unfinished(String),
}

pub(super) fn headings_for_formulas(
    text: &str,
    streaming: bool,
) -> (Cow<'_, str>, VecDeque<Found>) {
    let has_sign = signs().any(|signs| text.contains(signs.open));
    if !has_sign || text.contains(MASK) {
        return (text.into(), VecDeque::new());
    }
    let mut reader = Reader::new(text, streaming);
    while reader.done < text.len() {
        reader.read_on();
    }
    (reader.masked.into(), reader.found)
}

struct Reader<'a> {
    text: &'a str,
    streaming: bool,
    least_read: usize,
    masked: String,
    outermost_block: usize,
    done: usize,
    found: VecDeque<Found>,
    closing: Closing,
}

struct Next {
    from: usize,
    to: usize,
    formula: Found,
}

#[derive(Clone, Copy)]
struct Signs {
    open: &'static str,
    close: &'static str,
    sprig: Option<&'static str>,
}

struct FailedSearch {
    quotes: usize,
    to: usize,
}

type Unclosed = HashMap<&'static str, FailedSearch>;
type Closing = HashMap<&'static str, usize>;

#[derive(Clone, Copy)]
struct Lines {
    from: usize,
    to: usize,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str, streaming: bool) -> Self {
        Reader {
            text,
            streaming,
            least_read: LEAST_READ,
            masked: text.to_owned(),
            outermost_block: 0,
            done: 0,
            found: VecDeque::new(),
            closing: Closing::new(),
        }
    }

    fn read_on(&mut self) {
        let start = self.outermost_block;
        let end =
            end_of_next_empty_line(self.text, self.done + (self.done - start) + self.least_read);
        let mut settled = vec![];
        let mut unsettled = None;
        let mut depth = 0;
        let (mut quotes, mut starts_line) = (0, false);
        let mut unclosed = Unclosed::new();
        let mut lines: Option<Lines> = None;
        let mut starts_lines = None;
        let parser = Parser::new_ext(&self.masked[start..end], options());
        let defines = parser.reference_definitions().iter().next().is_some();
        for (ev, range) in parser.into_offset_iter() {
            let at = start + range.start;
            let from = at - usize::from(self.masked[..at].ends_with('\\'));
            if let Some(to) = starts_lines.take() {
                lines = Some(Lines { from, to });
            }
            if starts_line
                && from >= self.done
                && matches!(ev, Event::Text(_))
                && let Some(next) = read(
                    self.text,
                    from,
                    quotes,
                    self.streaming,
                    &mut unclosed,
                    &mut self.closing,
                )
            {
                self.done = next.to;
                if !defines
                    && lines.is_some_and(|lines| self.leaves_what_is_around_as_it_is(lines, &next))
                {
                    settled.push(next);
                } else {
                    unsettled = Some((next, depth == 1));
                    break;
                }
            }
            starts_line = starts_line_behind(&ev, &self.masked[at..]);
            match ev {
                Event::Start(Tag::Paragraph | Tag::Item) => starts_lines = Some(start + range.end),
                Event::Start(_) | Event::End(_) if starts_line => lines = None,
                _ => {}
            }
            match ev {
                Event::Start(tag) => {
                    if depth == 0 && !defines {
                        self.outermost_block = line_start(self.text, at);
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
        for next in settled {
            self.mask(&next);
            self.found.push_back(next.formula);
        }
        match unsettled {
            Some((next, is_outermost)) => self.settle(next, is_outermost),
            None => self.done = self.done.max(end),
        }
    }

    fn leaves_what_is_around_as_it_is(&self, lines: Lines, next: &Next) -> bool {
        let before = |at: usize| &self.text[line_start(self.text, at)..at];
        let mut margin = before(lines.from).to_owned();
        margin = margin.replace(|c| c != '>', " ");
        let is_first = line_start(self.text, lines.from) == line_start(self.text, next.from);
        if next.to > lines.to || !(is_first || before(next.from) == margin) {
            return false;
        }
        let rest = self.text[next.to..lines.to].trim_end();
        let Some((_, rest)) = rest.split_once('\n') else {
            return true;
        };
        let own = rest.strip_prefix(&margin).unwrap_or_default();
        let is_text = own.starts_with(char::is_alphabetic) || signs_at(own).is_some();
        let may_reach_out =
            rest.contains('|') || self.text[next.from..next.to].contains(['`', '<']);
        is_text && !may_reach_out
    }

    fn mask(&mut self, next: &Next) -> usize {
        let marks = (next.to - next.from).saturating_sub(2).max(1);
        let mask: String = "# ".chars().chain(repeat_n(MASK, marks)).collect();
        self.masked.replace_range(next.from..next.to, &mask);
        next.from + mask.len()
    }

    fn settle(&mut self, next: Next, is_outermost: bool) {
        let end = self.mask(&next);
        if ends_in_heading(&self.masked[self.outermost_block..end]) {
            self.found.push_back(next.formula);
            if is_outermost {
                self.outermost_block = next.to;
            }
        } else {
            let source = &self.text[next.from..next.to];
            self.masked.replace_range(next.from..end, source);
        }
    }
}

fn starts_line_behind(ev: &Event, from: &str) -> bool {
    match ev {
        Event::Start(Tag::Paragraph | Tag::Item) | Event::SoftBreak | Event::HardBreak => true,
        Event::Start(Tag::Heading { .. }) => !from.starts_with('#'),
        Event::TaskListMarker(_) => from[3..]
            .trim_start_matches([' ', '\t', '\r'])
            .starts_with('\n'),
        Event::Rule | Event::End(TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::Table) => true,
        Event::End(TagEnd::BlockQuote(_) | TagEnd::HtmlBlock | TagEnd::List(_)) => true,
        _ => false,
    }
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |at| at + 1)
}

fn end_of_next_empty_line(text: &str, at: usize) -> usize {
    let Some(rest) = text.as_bytes().get(at..) else {
        return text.len();
    };
    let Some(line) = rest.iter().position(|b| *b == b'\n') else {
        return text.len();
    };
    let mut end = at + line + 1;
    for line in text[end..].split_inclusive('\n') {
        end += line.len();
        if line.trim().is_empty() {
            break;
        }
    }
    end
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

fn signs() -> impl Iterator<Item = Signs> {
    let own = [("$$", "$$"), ("\\[", "\\]")].map(|(open, close)| Signs {
        open,
        close,
        sprig: None,
    });
    let of_sprigs = sprig::on().iter().flat_map(|half| {
        half.signs.iter().map(|signs| Signs {
            open: signs.open,
            close: signs.close,
            sprig: Some(half.text.about.name),
        })
    });
    own.into_iter().chain(of_sprigs)
}

fn signs_at(text: &str) -> Option<Signs> {
    signs().find(|signs| text.starts_with(signs.open))
}

fn read(
    text: &str,
    from: usize,
    quotes: usize,
    streaming: bool,
    unclosed: &mut Unclosed,
    closing: &mut Closing,
) -> Option<Next> {
    let Signs { open, close, sprig } = signs_at(&text[from..])?;
    let opens_as_it_closes = open == close;
    if (unclosed.get(close)).is_some_and(|known| from < known.to && quotes >= known.quotes) {
        return None;
    }
    let closes_another = closing.get(close) == Some(&from);
    let column = from - line_start(text, from);
    let mut source = String::new();
    let mut to = from;
    for line in text[from..].split_inclusive('\n') {
        let own = match source.is_empty() {
            true => line,
            false => without_marks(line, quotes, column),
        };
        if own.trim().is_empty() {
            break;
        }
        let inner = if source.is_empty() { open.len() } else { 0 };
        if let Some(at) = find(&own[inner..], close) {
            let end = inner + at + close.len();
            source.push_str(&own[..end]);
            let code = &source[open.len()..source.len() - close.len()];
            let has_code = !code.trim().is_empty();
            let is_formula = has_code && own[end..].trim().is_empty();
            if opens_as_it_closes && !is_formula && !closes_another {
                closing.insert(close, to + line.len() - own.len() + inner + at);
            }
            to += line.trim_end_matches(['\n', '\r']).len();
            let formula = match sprig {
                _ if streaming && !line.ends_with('\n') => Found::Unfinished(source),
                Some(sprig) => Found::Piece(Piece { sprig, source }),
                None => Found::Formula(source),
            };
            return is_formula.then_some(Next { from, to, formula });
        }
        source.push_str(own);
        to += line.len();
    }
    if streaming && to == text.len() && !closes_another {
        source.truncate(source.trim_end().len());
        let formula = Found::Unfinished(source);
        return Some(Next { from, to, formula });
    }
    if !opens_as_it_closes {
        unclosed.insert(close, FailedSearch { quotes, to });
    }
    None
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
