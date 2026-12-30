//! Reads the text of a shell command once, from its first letter to its last. Every letter comes out
//! in exactly one piece, whatever the text is.

use std::cell::OnceCell;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;

const KEYWORDS: [&str; 16] = [
    "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "until", "case",
    "esac", "function", "return", "exit",
];

const OPS: [&str; 19] = [
    "&&", "||", "2>&1", "&>>", "&>", ">>", ">&", ">(", "<&", "<<<", "<<-", "<<", "<(", "|&", "|",
    ";", ">", "<", "&",
];

const ENDS: [&str; 6] = ["&&", "||", "|&", "|", ";", "&"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ink {
    Plain,
    Command,
    Flag,
    Quoted,
    Variable,
    Keyword,
    Comment,
    Operator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Does {
    Gap,
    JoinsLines,
    EndsLine,
    Word,
    InsideWord,
    EndsCommand,
    Redirects,
    OpensGroup,
    ClosesGroup,
    DefinesFunction,
    Comment,
    Heredoc { asked_at: usize },
    HeredocEnd { asked_at: usize },
}

pub(crate) struct Piece {
    pub(crate) at: Range<usize>,
    pub(crate) ink: Ink,
    pub(crate) breaks_line: bool,
    pub(super) does: Does,
    pub(super) substitutions: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum In {
    Substitution,
    Group,
    List,
    Case,
    Quote,
    Tick,
    Brace,
    Math(u32),
    Doc,
}

struct Heredoc {
    asked_at: usize,
    end: String,
    tabs: bool,
    literal: bool,
}

struct Doc {
    asked_at: usize,
    text_end: usize,
    end: usize,
    depth: usize,
    rest: VecDeque<Heredoc>,
}

struct Line {
    start: usize,
    word: usize,
    end: usize,
}

type Lines<'a> = HashMap<(bool, &'a str), Vec<Line>>;

struct Scan<'a> {
    text: &'a str,
    lines: OnceCell<Lines<'a>>,
    i: usize,
    out: Vec<Piece>,
    stack: Vec<In>,
    docs: Vec<Doc>,
    pending: VecDeque<Heredoc>,
    quotes: usize,
    ticks: usize,
    substitutions: usize,
    expect: bool,
    fresh: bool,
}

pub(crate) fn pieces(text: &str) -> Vec<Piece> {
    let mut s = Scan {
        text,
        lines: OnceCell::new(),
        i: 0,
        out: vec![],
        stack: vec![],
        docs: vec![],
        pending: VecDeque::new(),
        quotes: 0,
        ticks: 0,
        substitutions: 0,
        expect: true,
        fresh: true,
    };
    loop {
        match s.docs.last() {
            Some(doc) if s.i >= doc.text_end => s.end_doc(),
            _ if s.i >= text.len() => return s.out,
            _ => match s.stack.last() {
                Some(In::Quote | In::Brace | In::Doc) => s.in_text(),
                _ => s.in_command(),
            },
        }
    }
}

impl<'a> Scan<'a> {
    fn rest(&self) -> &'a str {
        let end = self.docs.last().map_or(self.text.len(), |d| d.text_end);
        &self.text[self.i..end]
    }

    fn take(&mut self, len: usize, ink: Ink, does: Does) {
        let does = match (self.stack.last(), self.docs.last()) {
            (Some(In::Quote | In::Brace | In::Math(_) | In::List), _) => Does::InsideWord,
            (Some(In::Doc), Some(&Doc { asked_at, .. })) => Does::Heredoc { asked_at },
            _ => does,
        };
        self.emit(len, ink, does);
    }

    fn emit(&mut self, len: usize, ink: Ink, does: Does) {
        let at = self.i..self.i + len;
        self.i = at.end;
        self.out.push(Piece {
            at,
            ink,
            breaks_line: false,
            does,
            substitutions: self.substitutions,
        });
    }

    fn push(&mut self, new: In) {
        self.quotes += usize::from(matches!(new, In::Quote | In::Doc));
        self.ticks += usize::from(new == In::Tick);
        self.substitutions += usize::from(matches!(new, In::Substitution | In::Tick));
        self.stack.push(new);
    }

    fn pop(&mut self) {
        let old = self.stack.pop();
        self.quotes -= usize::from(matches!(old, Some(In::Quote | In::Doc)));
        self.ticks -= usize::from(old == Some(In::Tick));
        self.substitutions -= usize::from(matches!(old, Some(In::Substitution | In::Tick)));
    }

    fn word_goes_on(&mut self) {
        (self.expect, self.fresh) = (false, false);
    }

    fn command_starts(&mut self) {
        (self.expect, self.fresh) = (true, true);
    }

    fn substitution(&mut self) -> bool {
        let rest = self.rest();
        let (new, len) = if rest.starts_with("$((") {
            (In::Math(0), 3)
        } else if rest.starts_with("$(") {
            (In::Substitution, 2)
        } else if rest.starts_with("${") {
            (In::Brace, 2)
        } else if rest.starts_with('`') {
            (In::Tick, 1)
        } else {
            return false;
        };
        if new == In::Tick && self.ticks > 0 {
            while self.stack.last() != Some(&In::Tick) && self.stack.last() != Some(&In::Doc) {
                self.pop();
            }
            if self.stack.last() == Some(&In::Tick) {
                self.pop();
            }
            self.take(len, Ink::Variable, Does::InsideWord);
            self.word_goes_on();
            return true;
        }
        self.take(len, Ink::Variable, Does::Word);
        self.push(new);
        match new {
            In::Brace | In::Math(_) => self.word_goes_on(),
            _ => self.command_starts(),
        }
        true
    }

    fn in_text(&mut self) {
        let inside = *self.stack.last().expect("it is in one");
        let ink = match inside {
            In::Brace => Ink::Variable,
            _ => Ink::Quoted,
        };
        let rest = self.rest();
        match rest.as_bytes()[0] {
            b'"' if inside == In::Quote => {
                self.take(1, ink, Does::InsideWord);
                self.pop();
                return self.word_goes_on();
            }
            b'"' if inside == In::Brace => {
                self.take(1, Ink::Quoted, Does::InsideWord);
                return self.push(In::Quote);
            }
            b'\'' if inside == In::Brace => {
                let len = literal(rest);
                return self.take(len, Ink::Quoted, Does::InsideWord);
            }
            b'}' if inside == In::Brace => {
                self.take(1, ink, Does::InsideWord);
                return self.pop();
            }
            _ if self.substitution() => return,
            _ => {}
        }
        let rest = self.rest();
        let mut chars = rest.char_indices();
        let mut len = rest.len();
        let mut first = true;
        while let Some((j, c)) = chars.next() {
            let special = match c {
                '"' => inside != In::Doc,
                '\'' => inside == In::Brace,
                '}' => inside == In::Brace,
                '`' => true,
                '$' => rest[j + 1..].starts_with(['(', '{']),
                _ => false,
            };
            if special && !first {
                len = j;
                break;
            }
            if c == '\\' {
                chars.next();
            }
            first = false;
        }
        self.take(len, ink, Does::InsideWord);
    }

    fn in_command(&mut self) {
        if self.substitution() {
            return;
        }
        let rest = self.rest();
        let c = rest.chars().next().expect("there is more");
        let math = matches!(self.stack.last(), Some(In::Math(_)));
        if c == '\n' {
            self.take(1, Ink::Plain, Does::EndsLine);
            if !math {
                self.command_starts();
                self.start_doc();
            }
        } else if c.is_whitespace() || rest.starts_with("\\\n") {
            let (len, does) = match c {
                '\\' => (2, Does::JoinsLines),
                _ => (c.len_utf8(), Does::Gap),
            };
            self.take(len, Ink::Plain, does);
            self.fresh = true;
        } else if c == '#' && self.fresh && !math {
            let ends = |c| c == '\n' || c == '`' && self.ticks > 0;
            let len = rest.find(ends).unwrap_or(rest.len());
            self.take(len, Ink::Comment, Does::Comment);
        } else if c == '"' {
            self.take(1, Ink::Quoted, Does::Word);
            self.push(In::Quote);
        } else if c == '\'' {
            let len = literal(rest);
            self.take(len, Ink::Quoted, Does::Word);
            self.word_goes_on();
        } else if rest.starts_with("$'") {
            let len = 1 + escaped(&rest[1..]);
            self.take(len, Ink::Quoted, Does::Word);
            self.word_goes_on();
        } else if let Some(len) = var(rest) {
            self.take(len, Ink::Variable, Does::Word);
            self.word_goes_on();
        } else if c == '(' || c == ')' {
            self.paren(c == '(');
        } else if let Some(op) = OPS.iter().find(|op| rest.starts_with(**op)) {
            self.operator(op, math);
        } else {
            self.word();
        }
    }

    fn paren(&mut self, opens: bool) {
        let double = self.rest().starts_with(if opens { "((" } else { "))" });
        match (self.stack.last_mut(), opens) {
            (Some(In::Math(open)), true) => {
                *open += 1;
                self.take(1, Ink::Plain, Does::InsideWord);
            }
            (Some(In::Math(open)), false) if *open > 0 => {
                *open -= 1;
                self.take(1, Ink::Plain, Does::InsideWord);
            }
            (Some(In::Math(_)), false) => {
                self.take(1 + usize::from(double), Ink::Plain, Does::InsideWord);
                self.pop();
                self.word_goes_on();
            }
            (_, true) if double && self.expect => {
                self.take(2, Ink::Plain, Does::Word);
                self.push(In::Math(0));
                self.word_goes_on();
            }
            (_, true) => {
                let (new, does) = self.group();
                self.take(1, Ink::Plain, does);
                self.push(new);
                self.command_starts();
            }
            (Some(In::Substitution), false) => {
                self.pop();
                self.take(1, Ink::Plain, Does::InsideWord);
                self.word_goes_on();
            }
            (Some(In::Group | In::List), false) => {
                self.take(1, Ink::Plain, Does::ClosesGroup);
                self.pop();
                self.command_starts();
            }
            (_, false) => {
                self.take(1, Ink::Plain, Does::ClosesGroup);
                self.command_starts();
            }
        }
    }

    fn group(&self) -> (In, Does) {
        let word = (self.out.last())
            .filter(|p| matches!(p.does, Does::Word | Does::InsideWord))
            .map(|p| &self.text[p.at.clone()]);
        let after = self.rest()[1..].trim_start_matches([' ', '\t']);
        match word {
            _ if self.stack.last() == Some(&In::List) => (In::List, Does::InsideWord),
            Some(word) if word.ends_with('=') => (In::List, Does::InsideWord),
            _ if !self.expect && after.starts_with(')') => (In::Group, Does::DefinesFunction),
            Some(_) if !self.expect => (In::List, Does::InsideWord),
            _ => (In::Group, Does::OpensGroup),
        }
    }

    fn operator(&mut self, op: &str, math: bool) {
        let after = &self.rest()[op.len()..];
        let doc = match op {
            "<<" | "<<-" if !math => delimiter(after, op == "<<-", self.i),
            _ => None,
        };
        let ends = ENDS.contains(&op) && !math;
        let does = match op {
            _ if ends => Does::EndsCommand,
            "<(" | ">(" => Does::Word,
            _ => Does::Redirects,
        };
        self.take(op.len(), Ink::Operator, does);
        if let Some(p) = self.out.last_mut() {
            p.breaks_line = ends && op != "&" && self.quotes == 0;
        }
        self.pending.extend(doc);
        (self.expect, self.fresh) = (ends, true);
        if op.ends_with('(') && !math {
            self.push(In::Substitution);
            self.command_starts();
        }
    }

    fn word(&mut self) {
        let rest = self.rest();
        let len = word(rest);
        let w = &rest[..len];
        let (expect, case) = (self.expect, self.stack.last() == Some(&In::Case));
        let (starts_case, ends_case) = (w == "case" && expect, w == "esac" && expect && case);
        let brace = expect && matches!(w, "{" | "}" | "!");
        let (ink, expect) = if KEYWORDS.contains(&w) || brace {
            (Ink::Keyword, w != "in")
        } else if expect && !w.contains('=') {
            (Ink::Command, false)
        } else if w.starts_with('-') {
            (Ink::Flag, expect)
        } else {
            (Ink::Plain, expect)
        };
        self.take(len, ink, Does::Word);
        (self.expect, self.fresh) = (expect, false);
        if starts_case {
            self.push(In::Case);
        } else if ends_case {
            self.pop();
        }
    }

    fn start_doc(&mut self) {
        let Some(new) = self.pending.pop_front() else {
            return;
        };
        let asked_at = new.asked_at;
        let in_sub =
            (self.stack.iter()).any(|i| matches!(i, In::Substitution | In::Group | In::List));
        let to = self.i + self.rest().len();
        let ends = |line: &Line| {
            let after = self.text[line.word..line.end].strip_prefix(&new.end);
            after.is_some_and(|a| a.is_empty() || in_sub && a.starts_with(')'))
        };
        let lines = self.lines.get_or_init(|| lines(self.text));
        let same = lines.get(&(new.tabs, before_paren(&new.end)));
        let same = same.map_or(&[][..], |same| {
            &same[same.partition_point(|line| line.start < self.i)..]
        });
        let last = same
            .iter()
            .take_while(|line| line.start < to)
            .find(|l| ends(l));
        let (text_end, end) = last.map_or((to, to), |line| (line.start, line.word + new.end.len()));
        if new.literal && text_end > self.i {
            self.emit(text_end - self.i, Ink::Quoted, Does::Heredoc { asked_at });
        }
        let doc = Doc {
            asked_at,
            text_end,
            end,
            depth: self.stack.len(),
            rest: std::mem::take(&mut self.pending),
        };
        self.docs.push(doc);
        self.push(In::Doc);
    }

    fn end_doc(&mut self) {
        let doc = self.docs.pop().expect("one ends");
        while self.stack.len() > doc.depth {
            self.pop();
        }
        self.pending = doc.rest;
        if doc.end > self.i {
            let asked_at = doc.asked_at;
            self.emit(doc.end - self.i, Ink::Plain, Does::HeredocEnd { asked_at });
        }
        self.command_starts();
        if !self.pending.is_empty() && self.rest().starts_with('\n') {
            self.take(1, Ink::Plain, Does::EndsLine);
            self.start_doc();
        }
    }
}

fn before_paren(word: &str) -> &str {
    word.split(')').next().unwrap_or(word)
}

/// The lines that can end a heredoc, by their text up to a `)`, with and without the tabs that `<<-`
/// allows in front.
fn lines(text: &str) -> Lines<'_> {
    let mut lines = Lines::new();
    let with_tabs: &[bool] = match text.contains("<<-") {
        true => &[false, true],
        false => &[false],
    };
    let mut start = 0;
    for line in text.split('\n') {
        let end = start + line.len();
        for &tabs in with_tabs {
            let word = match tabs {
                true => line.trim_start_matches('\t'),
                false => line,
            };
            lines
                .entry((tabs, before_paren(word)))
                .or_default()
                .push(Line {
                    start,
                    word: end - word.len(),
                    end,
                });
        }
        start = end + 1;
    }
    lines
}

fn literal(rest: &str) -> usize {
    rest[1..].find('\'').map_or(rest.len(), |j| j + 2)
}

fn escaped(rest: &str) -> usize {
    let mut chars = rest.char_indices().skip(1);
    while let Some((j, c)) = chars.next() {
        match c {
            '\\' => drop(chars.next()),
            '\'' => return j + 1,
            _ => {}
        }
    }
    rest.len()
}

fn var(rest: &str) -> Option<usize> {
    let after = rest.strip_prefix('$')?;
    let n = after
        .find(|c: char| !(c.is_ascii_alphanumeric() || "_?@#".contains(c)))
        .unwrap_or(after.len());
    (n > 0).then_some(n + 1)
}

fn delimiter(after: &str, tabs: bool, asked_at: usize) -> Option<Heredoc> {
    let mut end = String::new();
    let mut literal = false;
    let mut quote = None;
    let mut chars = after.trim_start_matches([' ', '\t']).chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => end.push(c),
            (None, '"' | '\'') => (quote, literal) = (Some(c), true),
            (None, '\\') => {
                literal = true;
                end.extend(chars.next());
            }
            (None, c) if c.is_whitespace() || ";|&<>()".contains(c) => break,
            (None, c) => end.push(c),
        }
    }
    (literal || !end.is_empty()).then_some(Heredoc {
        asked_at,
        end,
        tabs,
        literal,
    })
}

fn word(rest: &str) -> usize {
    let mut chars = rest.char_indices();
    let mut first = true;
    while let Some((j, c)) = chars.next() {
        let ends = c.is_whitespace()
            || matches!(
                c,
                ';' | '|' | '&' | '>' | '<' | '(' | ')' | '"' | '\'' | '`'
            )
            || c == '$' && rest[j + 1..].starts_with(['(', '{', '\'']);
        if ends && !first {
            return j;
        }
        if c == '\\' {
            chars.next();
        }
        first = false;
    }
    rest.len()
}
