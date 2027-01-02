use std::collections::VecDeque;

const FIRST_LINES: usize = 80;
const LAST_LINES: usize = 120;
const TWO_LETTERS: usize = 2 * char::MAX.len_utf8();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub column: u16,
    pub row: u16,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Taken {
    pub name: String,
    pub text: String,
    pub lines: usize,
    pub lines_left_out: usize,
}

impl Taken {
    pub(crate) fn below(self, command_line: &str) -> Self {
        let text = if self.text.is_empty() {
            command_line.into()
        } else {
            format!("{command_line}\n{}", self.text)
        };
        Self { text, ..self }
    }
}

pub(crate) fn command_line(typed: &str, most_bytes: usize) -> Option<String> {
    let whole = format!("$ {typed}");
    if whole.len() <= most_bytes {
        return Some(whole);
    }
    let mut both_ends = BothEnds::within(most_bytes);
    both_ends.add(whole.as_bytes());
    both_ends.taken("").map(|taken| taken.text)
}

pub(crate) fn printable(text: &str) -> String {
    let signs = text.chars().filter_map(|sign| match sign {
        '\t' => Some(' '),
        '\n' => Some(sign),
        _ => (!sign.is_control()).then_some(sign),
    });
    signs.collect()
}

pub(crate) fn lossy(text: Vec<u8>) -> String {
    String::from_utf8(text)
        .unwrap_or_else(|wrong| String::from_utf8_lossy(wrong.as_bytes()).into_owned())
}

#[derive(Default)]
pub(crate) struct BothEnds {
    most_bytes: usize,
    first: Vec<u8>,
    behind_first: VecDeque<u8>,
    bytes: usize,
    line_ends: usize,
    line_ends_behind: usize,
}

impl BothEnds {
    pub(crate) fn within(most_bytes: usize) -> Self {
        Self {
            most_bytes,
            ..Self::default()
        }
    }

    pub(crate) fn add(&mut self, more: &[u8]) {
        let text_end = more.iter().rposition(|byte| *byte != b'\n');
        let text_end = text_end.map_or(0, |last| last + 1);
        if text_end > 0 {
            self.keep(&vec![b'\n'; self.line_ends_behind]);
            self.keep(&more[..text_end]);
            self.line_ends_behind = 0;
        }
        self.line_ends_behind += more.len() - text_end;
    }

    fn keep(&mut self, more: &[u8]) {
        self.bytes += more.len();
        self.line_ends += more.iter().filter(|byte| **byte == b'\n').count();
        let room = self.most_bytes - self.first.len();
        let (first, behind) = more.split_at(room.min(more.len()));
        self.first.extend(first);
        self.behind_first.extend(behind);
        let too_many = self.behind_first.len().saturating_sub(self.most_bytes);
        self.behind_first.drain(..too_many);
    }

    pub(crate) fn whole(self) -> String {
        lossy(self.first) + &"\n".repeat(self.line_ends_behind)
    }

    pub(crate) fn taken(self, name: &str) -> Option<Taken> {
        let lines = match self.bytes {
            0 => 0,
            _ => self.line_ends + 1,
        };
        let is_whole = self.bytes <= self.most_bytes && lines <= FIRST_LINES + LAST_LINES;
        let (text, lines_left_out) = if is_whole {
            (lossy(self.first), 0)
        } else {
            self.without_the_middle(lines)?
        };
        Some(Taken {
            name: name.into(),
            text: printable(&text),
            lines,
            lines_left_out,
        })
    }

    fn without_the_middle(mut self, lines: usize) -> Option<(String, usize)> {
        let room = self.most_bytes.checked_sub(left_out(lines).len())?;
        if room < TWO_LETTERS {
            return None;
        }
        let from_first = self.most_bytes - self.behind_first.len();
        let from_first = &self.first[self.first.len().saturating_sub(from_first)..];
        let last = lossy([from_first, self.behind_first.make_contiguous()].concat());
        let first = lossy(self.first);
        let (first, last) = (first_lines(&first), last_lines(&last));
        let first = beginning_of(first, room.saturating_sub(last.len()).max(room / 2));
        let last = end_of(last, room - first.len());
        let shown = [first, last].map(|end| end.matches('\n').count() + 1);
        let count = lines.saturating_sub(shown.iter().sum());
        Some(([first, &left_out(count), last].concat(), count))
    }
}

fn left_out(lines: usize) -> String {
    match lines {
        0 => "\n… part left out …\n".into(),
        1 => "\n… 1 line left out …\n".into(),
        _ => format!("\n… {lines} lines left out …\n"),
    }
}

fn first_lines(text: &str) -> &str {
    let end = text.match_indices('\n').nth(FIRST_LINES - 1);
    end.map_or(text, |(end, _)| &text[..end])
}

fn last_lines(text: &str) -> &str {
    let before = text.rmatch_indices('\n').nth(LAST_LINES - 1);
    before.map_or(text, |(before, _)| &text[before + 1..])
}

fn beginning_of(text: &str, most_bytes: usize) -> &str {
    if text.len() <= most_bytes {
        return text;
    }
    let cut = text.floor_char_boundary(most_bytes);
    let line_end = text.as_bytes()[..=cut].iter().rposition(|b| *b == b'\n');
    &text[..line_end.unwrap_or(cut)]
}

fn end_of(text: &str, most_bytes: usize) -> &str {
    if text.len() <= most_bytes {
        return text;
    }
    let cut = text.ceil_char_boundary(text.len() - most_bytes);
    let line_end = text.as_bytes()[cut - 1..].iter().position(|b| *b == b'\n');
    &text[line_end.map_or(cut, |line_end| cut + line_end)..]
}
