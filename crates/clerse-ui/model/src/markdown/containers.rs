use std::ops::Range;

pub(super) enum Container {
    Quote,
    Item { indent: usize },
}

impl Container {
    pub(super) fn item(source: &str, range: Range<usize>) -> Self {
        let bytes = source.as_bytes();
        let count =
            |from: usize, is: fn(&u8) -> bool| bytes[from..].iter().take_while(|b| is(b)).count();
        // pulldown_cmark, firstpass.rs: `start: container_start - outer_indent`, bytes less columns.
        let outer_indent = count(range.start, |b| b" \t\r\n>".contains(b));
        let marker = range.start + outer_indent;
        let marker_len = count(marker, u8::is_ascii_digit) + 1;

        let line_start = (bytes[..marker].iter())
            .rposition(|b| b"\r\n".contains(b))
            .map_or(0, |end| end + 1);
        let mut line = Line::new(&bytes[line_start..]);
        line.go_to(marker + marker_len - line_start);
        let blanks = line.take_blanks(5);
        let starts_with_code = blanks == 5;
        let blanks_of_marker = if starts_with_code || line.is_blank_from_here() {
            1
        } else {
            blanks
        };
        Container::Item {
            indent: outer_indent + marker_len + blanks_of_marker,
        }
    }
}

pub(super) fn marks_len(containers: &[Container], line: &str) -> usize {
    let mut line = Line::new(line.as_bytes());
    for container in containers {
        let before = line.at;
        let goes_on = match container {
            Container::Quote => {
                line.take_blanks(3);
                line.take_quote_mark()
            }
            Container::Item { indent } => line.take_blanks(*indent) == *indent || line.is_at_end(),
        };
        if !goes_on {
            return before;
        }
    }
    line.at
}

struct Line<'a> {
    bytes: &'a [u8],
    at: usize,
    after_tab: usize,
    left_of_tab: usize,
}

impl<'a> Line<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Line {
            bytes,
            at: 0,
            after_tab: 0,
            left_of_tab: 0,
        }
    }

    fn go_to(&mut self, at: usize) {
        let tab = self.bytes[..at].iter().rposition(|b| *b == b'\t');
        self.after_tab = tab.map_or(0, |tab| tab + 1);
        self.at = at;
    }

    fn is_at_end(&self) -> bool {
        matches!(self.bytes.get(self.at), None | Some(b'\r' | b'\n'))
    }

    fn is_blank_from_here(&self) -> bool {
        let mut rest = self.bytes[self.at..].iter();
        let after = rest.find(|b| !b" \t\x0b\x0c".contains(b));
        matches!(after, None | Some(b'\r' | b'\n'))
    }

    fn take_quote_mark(&mut self) -> bool {
        let is_quote = self.bytes.get(self.at) == Some(&b'>');
        if is_quote {
            self.at += 1;
            self.take_blanks(1);
        }
        is_quote
    }

    fn take_blanks(&mut self, columns: usize) -> usize {
        let mut taken = self.left_of_tab.min(columns);
        self.left_of_tab -= taken;
        while taken < columns {
            let wide = match self.bytes.get(self.at) {
                Some(b' ') => 1,
                Some(b'\t') => 4 - (self.at - self.after_tab) % 4,
                _ => break,
            };
            self.at += 1;
            if self.bytes[self.at - 1] == b'\t' {
                self.after_tab = self.at;
            }
            let used = wide.min(columns - taken);
            self.left_of_tab = wide - used;
            taken += used;
        }
        taken
    }
}
