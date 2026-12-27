use super::options;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::collections::VecDeque;
use std::iter::repeat_n;

pub(super) const MASK: char = '\u{1}';
const PART: usize = 2048;

#[derive(Debug, PartialEq)]
pub(super) enum Found {
    Formula(String),
    Unfinished(String),
}

/// Puts a heading of the same length in the place of each formula on lines of its own, so that
/// Markdown leaves its signs alone and every byte behind it stays where it was.
pub(super) fn set_apart(text: &str, streaming: bool) -> (Cow<'_, str>, VecDeque<Found>) {
    let has_sign = text.contains("$$") || text.contains("\\[");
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
    /// How much is read at once at least: what is behind it is not read again for each formula.
    part: usize,
    masked: String,
    /// Where the outermost block starts that `done` lies in.
    block: usize,
    done: usize,
    found: VecDeque<Found>,
}

struct Next {
    from: usize,
    to: usize,
    formula: Found,
}

/// The lines of text a formula was found in.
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
            part: PART,
            masked: text.to_owned(),
            block: 0,
            done: 0,
            found: VecDeque::new(),
        }
    }

    fn read_on(&mut self) {
        let start = self.block;
        let end = next_gap(self.text, self.done + (self.done - start) + self.part);
        let mut settled = vec![];
        let mut unsettled = None;
        let mut depth = 0;
        let (mut quotes, mut starts_line, mut unclosed) = (0, false, 0);
        let mut lines: Option<Lines> = None;
        let mut starts_lines = None;
        let parser = Parser::new_ext(&self.masked[start..end], options());
        // Link definitions are no event, and what the line below them is depends on them.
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
                && let Some(next) = self.formula_at(from, quotes, &mut unclosed)
            {
                self.done = next.to;
                if !defines && lines.is_some_and(|lines| self.leaves_the_rest(lines, &next)) {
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
                        self.block = line_start(self.text, at);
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

    fn formula_at(&self, from: usize, quotes: usize, unclosed: &mut usize) -> Option<Next> {
        read(self.text, from, quotes, self.streaming, unclosed).map(|(to, formula)| Next {
            from,
            to,
            formula,
        })
    }

    /// Whether Markdown reads what is around the formula the same with a heading in its place.
    fn leaves_the_rest(&self, lines: Lines, next: &Next) -> bool {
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
        // A code span, a tag or a table could reach from one into the other.
        is_text && !rest.contains('|') && !self.text[next.from..next.to].contains(['`', '<'])
    }

    fn mask(&mut self, next: &Next) -> usize {
        let marks = (next.to - next.from).saturating_sub(2).max(1);
        let mask: String = "# ".chars().chain(repeat_n(MASK, marks)).collect();
        self.masked.replace_range(next.from..next.to, &mask);
        next.from + mask.len()
    }

    fn settle(&mut self, next: Next, is_outermost: bool) {
        let end = self.mask(&next);
        if ends_in_heading(&self.masked[self.block..end]) {
            self.found.push_back(next.formula);
            if is_outermost {
                self.block = next.to;
            }
        } else {
            let source = &self.text[next.from..next.to];
            self.masked.replace_range(next.from..end, source);
        }
    }
}

/// Whether a text right behind the event is at the start of a line. In a list without empty lines
/// a text has no paragraph around it.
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

/// The end of the first empty line from `at` on. No formula and no line of text goes past it.
fn next_gap(text: &str, at: usize) -> usize {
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

fn signs_at(text: &str) -> Option<&'static str> {
    [("$$", "$$"), ("\\[", "\\]")]
        .into_iter()
        .find_map(|(open, close)| text.starts_with(open).then_some(close))
}

/// `unclosed`: how far the text is known to have no `\]`.
fn read(
    text: &str,
    from: usize,
    quotes: usize,
    streaming: bool,
    unclosed: &mut usize,
) -> Option<(usize, Found)> {
    let close = signs_at(&text[from..])?;
    if close == "\\]" && from < *unclosed {
        return None;
    }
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
        let inner = if source.is_empty() { 2 } else { 0 };
        if let Some(at) = find(&own[inner..], close) {
            let end = inner + at + close.len();
            source.push_str(&own[..end]);
            let has_code = !source[2..source.len() - 2].trim().is_empty();
            let is_alone = own[end..].trim().is_empty();
            to += line.trim_end_matches(['\n', '\r']).len();
            let found = match streaming && !line.ends_with('\n') {
                true => Found::Unfinished(source),
                false => Found::Formula(source),
            };
            return (has_code && is_alone).then_some((to, found));
        }
        source.push_str(own);
        to += line.len();
    }
    if streaming && to == text.len() {
        source.truncate(source.trim_end().len());
        return Some((to, Found::Unfinished(source)));
    }
    if close == "\\]" {
        *unclosed = to;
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
