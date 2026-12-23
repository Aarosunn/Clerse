//! What a terminal would leave on the screen of the text a program wrote for one: its words,
//! without the codes for colours, the cursor, titles, links and the bell. Clerse draws no colours of
//! its own for them.
//!
//! For text as it is prepared to be drawn; what is stored keeps its codes. Not for what the user
//! allows or denies: there each hidden character is shown (`derive::plain_line`).

use std::borrow::Cow;
use std::iter::Peekable;
use std::str::Chars;

/// No code moves the cursor further than this past the end of its line.
const FURTHEST: usize = 1000;

/// `text` as a terminal shows it, line by line. A code cut off at the end of the text is not shown
/// either: a reply on its way ends anywhere.
pub fn shown(text: &str) -> Cow<'_, str> {
    // 0xc2 begins, among others, the control characters past ASCII.
    let special = |b: u8| (b < b' ' && b != b'\n' && b != b'\t') || b == 0x7f || b == 0xc2;
    if !text.bytes().any(special) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut line = Line::default();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' => {
                out.extend(line.chars.drain(..));
                out.push('\n');
                line.at = 0;
            }
            '\r' => line.at = 0,
            '\u{8}' => line.at = line.at.saturating_sub(1),
            '\u{1b}' => match chars.next_if(|c| !c.is_control()) {
                Some('[') => line.control(&mut chars),
                Some(']' | 'P' | 'X' | '^' | '_') => skip_string(&mut chars),
                // Which letters there are: ESC ( B.
                Some(' '..='/') => {
                    while chars.next_if(|c| (' '..='/').contains(c)).is_some() {}
                    chars.next_if(|c| !c.is_control());
                }
                _ => {}
            },
            '\u{9b}' => line.control(&mut chars),
            '\u{90}' | '\u{98}' | '\u{9d}'..='\u{9f}' => skip_string(&mut chars),
            c if c.is_control() && c != '\t' => {}
            c => line.put(c),
        }
    }
    out.extend(line.chars);
    out.into()
}

/// A title, a link: up to BEL or ESC \, but never past its line.
fn skip_string(chars: &mut Peekable<Chars>) {
    while let Some(c) = chars.next_if(|c| *c != '\n') {
        if matches!(c, '\u{7}' | '\u{9c}') {
            return;
        }
        if c == '\u{1b}' {
            chars.next_if_eq(&'\\');
            return;
        }
    }
}

/// The line being written, and where the next character goes.
#[derive(Default)]
struct Line {
    chars: Vec<char>,
    at: usize,
}

impl Line {
    fn put(&mut self, c: char) {
        if self.at < self.chars.len() {
            self.chars[self.at] = c;
        } else {
            self.chars.resize(self.at, ' ');
            self.chars.push(c);
        }
        self.at += 1;
    }

    /// The rest of `ESC [ numbers letter`. Those that stay in their line do what they say.
    fn control(&mut self, chars: &mut Peekable<Chars>) {
        let mut numbers = String::new();
        while let Some(c) = chars.next_if(|c| !c.is_control()) {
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
            ('K' | 'J', 0) => self.chars.truncate(self.at),
            ('K', 1) => {
                let end = (self.at + 1).min(self.chars.len());
                self.chars[..end].fill(' ');
            }
            ('K', 2) => self.chars.clear(),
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
            // Colours, also of 256 and with colons; a code between the letters of a word.
            ("\u{1b}[32m\u{2713}\u{1b}[0m ok", "\u{2713} ok"),
            ("\u{1b}[38;5;208mo\u{1b}[1mk\u{1b}[m \u{1b}[4:3mx", "ok x"),
            ("\u{9b}31mred", "red"),
            // A title, a link, a string of another kind; one without an end keeps to its line.
            ("\u{1b}]0;title\u{7}a", "a"),
            (
                "\u{1b}]8;;http://x\u{1b}\\link\u{1b}]8;;\u{1b}\\ b",
                "link b",
            ),
            ("\u{1b}P1$r0m\u{1b}\\c", "c"),
            ("\u{1b}]0;never closed\nnext", "\nnext"),
            // The bell, a letter struck out, other letters, a reset, a zero byte.
            ("ding\u{7} abx\u{8}c \u{1b}(B\u{1b}c\0.", "ding abc ."),
            // A line written again: what the new one does not reach stays, unless it is wiped.
            ("  5%\r 50%\r100%", "100%"),
            ("loading\rdone", "doneing"),
            ("loading\r\u{1b}[Kdone", "done"),
            ("loading\u{1b}[2K\rdone", "done"),
            ("windows\r\nline\r\n", "windows\nline\n"),
            // The cursor in its line; over lines it does not move.
            ("abc\u{1b}[2Dx\u{1b}[3Cy", "axc  y"),
            ("abc\u{1b}[1Gx\u{1b}[1A\u{1b}[2J", "xbc"),
            // Cut off anywhere, or broken by a line's end.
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

    /// However a coloured text is cut into pieces, no part of a code is ever shown.
    #[test]
    fn a_text_on_its_way_never_shows_half_a_code() {
        let text = "\u{1b}[1;32mok\u{1b}[0m \u{1b}]8;;http://x\u{7}link\u{1b}]8;;\u{7}";
        for (at, _) in text.char_indices() {
            let so_far = shown(&text[..at]);
            assert!("ok link".starts_with(&*so_far), "{so_far:?}");
        }
    }
}
