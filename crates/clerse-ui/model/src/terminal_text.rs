use std::borrow::Cow;
use std::iter::{Enumerate, Peekable};
use std::str::Chars;

type Written<'a> = Peekable<Enumerate<Chars<'a>>>;

const FURTHEST: usize = 1000;
const MOST_ADDED: usize = 1_000_000;

pub fn shown(text: &str) -> Cow<'_, str> {
    let special = |b: u8| (b < b' ' && b != b'\n' && b != b'\t') || b == 0x7f || b == 0xc2;
    if !text.bytes().any(special) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    each_shown(text, |_, c| out.push(c));
    out.into()
}

pub fn each_shown(text: &str, mut show_nth_of_text: impl FnMut(usize, char)) {
    let mut line = Line {
        chars: vec![],
        at: 0,
        blank: 0,
        may_add: MOST_ADDED,
    };
    let mut chars = text.chars().enumerate().peekable();
    while let Some((nth, c)) = chars.next() {
        match c {
            '\n' => {
                line.chars
                    .drain(..)
                    .for_each(|(nth, c)| show_nth_of_text(nth, c));
                show_nth_of_text(nth, '\n');
                (line.at, line.blank) = (0, 0);
            }
            '\r' => line.at = 0,
            '\u{8}' => line.at = line.at.saturating_sub(1),
            '\u{1b}' => match next_if(&mut chars, |c| !c.is_control()) {
                Some('[') => line.control(&mut chars),
                Some(']' | 'P' | 'X' | '^' | '_') => skip_string(&mut chars),
                Some(' '..='/') => {
                    while next_if(&mut chars, |c| (' '..='/').contains(&c)).is_some() {}
                    next_if(&mut chars, |c| !c.is_control());
                }
                _ => {}
            },
            '\u{9b}' => line.control(&mut chars),
            '\u{90}' | '\u{98}' | '\u{9d}'..='\u{9f}' => skip_string(&mut chars),
            c if c.is_control() && c != '\t' => {}
            c => line.put(nth, c),
        }
    }
    line.chars
        .into_iter()
        .for_each(|(nth, c)| show_nth_of_text(nth, c));
}

fn next_if(chars: &mut Written, is: impl Fn(char) -> bool) -> Option<char> {
    chars.next_if(|(_, c)| is(*c)).map(|(_, c)| c)
}

fn skip_string(chars: &mut Written) {
    while let Some(c) = next_if(chars, |c| c != '\n') {
        if matches!(c, '\u{7}' | '\u{9c}') {
            return;
        }
        if c == '\u{1b}' {
            next_if(chars, |c| c == '\\');
            return;
        }
    }
}

struct Line {
    chars: Vec<(usize, char)>,
    at: usize,
    blank: usize,
    may_add: usize,
}

impl Line {
    fn put(&mut self, nth: usize, c: char) {
        if self.at < self.chars.len() {
            self.chars[self.at] = (nth, c);
            self.blank = self.blank.min(self.at);
        } else {
            let added = (self.at - self.chars.len()).min(self.may_add);
            self.may_add -= added;
            self.at = self.chars.len() + added;
            self.chars.resize(self.at, (nth, ' '));
            self.chars.push((nth, c));
        }
        self.at += 1;
    }

    fn control(&mut self, chars: &mut Written) {
        let mut numbers = String::new();
        while let Some(c) = next_if(chars, |c| !c.is_control()) {
            match c {
                '0'..='?' => numbers.push(c),
                ' '..='/' => {}
                _ => return self.act(c, numbers.split(';').next().and_then(|n| n.parse().ok())),
            }
        }
    }

    fn act(&mut self, letter: char, n: Option<usize>) {
        let by = n.unwrap_or(1).max(1);
        let furthest = self.chars.len() + FURTHEST;
        match (letter, n.unwrap_or(0)) {
            ('K' | 'J', 0) => {
                self.chars.truncate(self.at);
                self.blank = self.blank.min(self.at);
            }
            ('K', 1) => {
                let end = (self.at + 1).min(self.chars.len());
                let filled = self.chars[..end].iter_mut().skip(self.blank);
                filled.for_each(|(_, c)| *c = ' ');
                self.blank = self.blank.max(end);
            }
            ('K', 2) => {
                self.chars.clear();
                self.blank = 0;
            }
            ('C', _) => self.at = self.at.saturating_add(by).min(furthest),
            ('D', _) => self.at = self.at.saturating_sub(by),
            ('G', _) => self.at = (by - 1).min(furthest),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_for_a_terminal_leave_what_it_would_show() {
        let table = [
            ("\u{1b}[32m\u{2713}\u{1b}[0m ok", "\u{2713} ok"),
            ("\u{1b}[38;5;208mo\u{1b}[1mk\u{1b}[m \u{1b}[4:3mx", "ok x"),
            ("\u{9b}31mred", "red"),
            ("\u{1b}]0;title\u{7}a", "a"),
            (
                "\u{1b}]8;;http://x\u{1b}\\link\u{1b}]8;;\u{1b}\\ b",
                "link b",
            ),
            ("\u{1b}P1$r0m\u{1b}\\c", "c"),
            ("\u{1b}]0;never closed\nnext", "\nnext"),
            ("ding\u{7} abx\u{8}c \u{1b}(B\u{1b}c\0.", "ding abc ."),
            ("  5%\r 50%\r100%", "100%"),
            ("loading\rdone", "doneing"),
            ("loading\r\u{1b}[Kdone", "done"),
            ("loading\u{1b}[2K\rdone", "done"),
            ("windows\r\nline\r\n", "windows\nline\n"),
            ("abc\u{1b}[2Dx\u{1b}[3Cy", "axc  y"),
            ("abc\u{1b}[1Gx\u{1b}[1A\u{1b}[2J", "xbc"),
            ("abc\u{1b}[2D\u{1b}[1K", "  c"),
            ("abc\u{1b}[2D\u{1b}[1K\rx\u{1b}[1K", "  c"),
            ("ab\u{1b}[1K\rx\u{1b}[2Ky\u{1b}[1Kz", "  z"),
            ("ab\u{1b}[1K\r\u{1b}[Kxy\u{1b}[1K", "  "),
            ("ab\u{1b}[1K\nxy\u{1b}[1K.", "  \n  ."),
            ("a\u{1b}", "a"),
            ("a\u{1b}[3", "a"),
            ("a\u{1b}]8;;htt", "a"),
            ("a\u{1b}[3\nb", "a\nb"),
            (
                "tab\tcaf\u{e9} \u{a0}\u{1f600}\u{1b}[0m",
                "tab\tcaf\u{e9} \u{a0}\u{1f600}",
            ),
        ];
        for (wrote, shows) in table {
            assert_eq!(shown(wrote), shows, "{wrote:?}");
        }
        let far = shown("a\u{1b}[99999999999Cb\u{1b}[4000000000Cc").len();
        assert!(far <= 2 * FURTHEST + 10, "{far}");
        assert!(matches!(shown("plain\n\ttext \u{e9}"), Cow::Borrowed(_)));
    }

    #[test]
    fn moves_of_the_cursor_do_not_blow_a_text_up() {
        let size = 256 * 1024;
        for part in [
            "\u{1b}[1000Cb",
            "\u{1b}[999Gb\n",
            "\u{1b}[1000Cb\n",
            "b\n\u{1b}[C",
        ] {
            let wrote = part.repeat(size / part.len());
            let shows = shown(&wrote);
            assert!(shows.len() < MOST_ADDED + size, "{part:?}: {}", shows.len());
            let letters = |text: &str| text.matches('b').count();
            assert_eq!(letters(&shows), letters(&wrote), "{part:?}");
        }
        let apart = "\u{1b}[1Cword".repeat(500);
        assert_eq!(shown(&apart), " word".repeat(500), "past the furthest move");
    }

    #[test]
    fn a_text_on_its_way_never_shows_half_a_code() {
        let text = "\u{1b}[1;32mok\u{1b}[0m \u{1b}]8;;http://x\u{7}link\u{1b}]8;;\u{7}";
        for (at, _) in text.char_indices() {
            let so_far = shown(&text[..at]);
            assert!("ok link".starts_with(&*so_far), "{so_far:?}");
        }
    }
}
