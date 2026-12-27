use crate::doc::read_all;
use crate::latex::{parse_latex, raw_command};
use crate::node::{DEEPEST, Fence, Node, Row, pair, segment, typed_sym, without_group};
use crate::rules::has_words;
use unicode_segmentation::UnicodeSegmentation;

pub const MATH_SIGNS: &str = "≤≥≠×÷−";
const LONGEST_COMMAND: usize = 2000;

#[derive(Clone, Debug, PartialEq)]
pub enum El {
    Ch(char),
    Node(Node),
}

pub fn els(text: &str) -> Vec<El> {
    text.chars().map(El::Ch).collect()
}

pub fn to_typed(row: &[Node]) -> String {
    spelled(row, true)
}

fn spelled(row: &[Node], is_end: bool) -> String {
    #[cfg(test)]
    crate::work::add(1);
    let mut out = String::new();
    let mut at = 0;
    while at < row.len() {
        let before = at.checked_sub(1).map(|i| &row[i]);
        let is_word = |n: &Node| n.is_letter() || matches!(n, Node::Sym(s) if s.is_word());
        let word = row[at..].iter().take_while(|n| is_word(n)).count();
        let is_last = is_end && at + 1 == row.len();
        let piece = if word > 0 {
            letters(&row[at..at + word], at == 0)
        } else if is_powered_fraction(&row[at], row.get(at + 1)) {
            format!("({})", piece(&row[at], false))
        } else {
            piece(&row[at], is_last)
        };
        if needs_space(before, &row[at], &out, &piece) {
            out.push(' ');
        }
        out.push_str(&piece);
        at += word.max(1);
    }
    out
}

fn is_powered_fraction(node: &Node, next: Option<&Node>) -> bool {
    matches!((node, next), (Node::Frac(..), Some(Node::Script { .. })))
}

fn needs_space(before: Option<&Node>, node: &Node, out: &str, piece: &str) -> bool {
    let Some(before) = before else { return false };
    let (last, first) = (out.chars().last(), piece.chars().next());
    match (before, node) {
        (Node::Script { .. }, Node::Fence(_)) => false,
        (Node::Script { .. } | Node::Frac(..) | Node::Raw(_), node) => {
            node.is_operand() && !matches!(node, Node::Script { .. })
        }
        (Node::Sym(sym), node) if sym.is_command() => {
            node.is_operand() && !matches!(node, Node::Script { .. })
        }
        (before, Node::Frac(..)) => before.is_operand(),
        _ => last.zip(first).is_some_and(|(a, b)| pair(a, b).is_some()),
    }
}

fn letters(run: &[Node], is_first: bool) -> String {
    let typed: Vec<String> = run.iter().map(|n| piece(n, false)).collect();
    let joined = typed.concat();
    let chars: Vec<char> = joined.chars().collect();
    if segment(&chars, is_first) == run {
        joined
    } else {
        typed.join(" ")
    }
}

fn piece(node: &Node, is_end: bool) -> String {
    match node {
        Node::Char(c) => c.to_string(),
        Node::Sym(sym) => sym.typed.into(),
        Node::Script { sub, sup } => {
            let is_last = is_end && sup.is_none();
            script('_', sub.as_ref(), is_last) + &script('^', sup.as_ref(), is_end)
        }
        Node::Frac(num, den) if num.is_empty() && den.is_empty() => "/".into(),
        Node::Frac(num, den) => format!("{}/{}", term(num, false), term(den, is_end)),
        Node::Root(body) => format!("sqrt({})", spelled(body, false)),
        Node::Fence(fence) => {
            let close = fence.close.map_or_else(String::new, String::from);
            let body = spelled(&fence.body, is_end && fence.close.is_none());
            format!("{}{body}{close}", fence.open)
        }
        Node::Group(body) => format!("({})", spelled(body, false)),
        Node::Raw(code) => code.clone(),
    }
}

fn script(sign: char, row: Option<&Row>, is_end: bool) -> String {
    let is_bare = |typed: &str| is_bare_script(sign, typed);
    row.map_or_default(|row| match is_before_a_remark(sign, row, is_end) {
        true => format!("{sign}{}", spelled(row, is_end)),
        false => format!("{sign}{}", in_brackets(row, is_bare, is_end)),
    })
}

fn is_before_a_remark(sign: char, row: &[Node], is_end: bool) -> bool {
    let Some((Node::Fence(last), before)) = row.split_last() else {
        return false;
    };
    let is_remark = has_words(&last.body) || (is_end && last.close.is_none());
    let is_plain = before.iter().all(|n| n.slots().is_empty());
    is_remark && is_plain && is_bare_script(sign, &spelled(before, false))
}

fn term(row: &[Node], is_end: bool) -> String {
    in_brackets(row, |typed| is_bare_term(row, typed), is_end)
}

fn in_brackets(row: &[Node], is_bare: impl Fn(&str) -> bool, is_end: bool) -> String {
    let is_unfinished = is_end && matches!(row, [Node::Fence(fence)] if fence.close.is_none());
    let typed = spelled(row, is_unfinished);
    if is_unfinished || is_bare(&typed) {
        typed
    } else {
        format!("({typed})")
    }
}

fn is_bare_script(sign: char, typed: &str) -> bool {
    let body = typed.strip_prefix(['+', '-']).filter(|_| sign == '^');
    let body = body.unwrap_or(typed);
    let is_number = |part: &str| part.chars().all(|c| c.is_ascii_digit()) && !part.is_empty();
    let is_decimal = (body.split_once('.')).is_some_and(|(a, b)| is_number(a) && is_number(b));
    let is_word = !body.is_empty() && body.chars().all(char::is_alphanumeric);
    is_word || is_decimal || matches!(typed, "*" | "+" | "-")
}

fn is_bare_term(row: &[Node], typed: &str) -> bool {
    let is_group = matches!(row, [Node::Fence(_)]);
    let is_part = |n: &Node| n.is_operand() && !matches!(n, Node::Frac(..));
    !row.is_empty() && !is_group && row.iter().all(is_part) && !has_space_outside_brackets(typed)
}

fn has_space_outside_brackets(typed: &str) -> bool {
    let mut depth = 0;
    typed.chars().any(|c| {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        c == ' ' && depth <= 0
    })
}

pub struct Parsed {
    pub row: Row,
    pub starts: Vec<usize>,
}

pub fn parse_typed(els: &[El], keep_apart: Option<usize>) -> Parsed {
    let mut parser = Parser {
        els,
        at: 0,
        depth: 0,
        keep_apart,
    };
    parser.row(End::All)
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    All,
    Bracket,
    Brace,
    Term,
}

struct Parser<'a> {
    els: &'a [El],
    at: usize,
    depth: usize,
    keep_apart: Option<usize>,
}

pub fn is_operator(c: char) -> bool {
    "+-*=<>~|,;:".contains(c) || MATH_SIGNS.contains(c)
}

pub fn ends_term(c: char) -> bool {
    match c.is_ascii() {
        true => !c.is_ascii_alphanumeric() && !" !'()*+-/<=>[]^_`{|~".contains(c),
        false => !is_letter(c) && !MATH_SIGNS.contains(c),
    }
}

fn is_letter(c: char) -> bool {
    let joins = || format!("a{c}").graphemes(true).count() == 1;
    c.is_alphanumeric() || (!c.is_ascii() && joins())
}

impl Parser<'_> {
    fn char_at(&self, at: usize) -> Option<char> {
        match self.els.get(at) {
            Some(El::Ch(c)) => Some(*c),
            _ => None,
        }
    }

    fn run(&self, from: usize, fits: impl Fn(char) -> bool) -> usize {
        let mut end = from;
        while self.char_at(end).is_some_and(&fits) && (end == from || self.keep_apart != Some(end))
        {
            end += 1;
        }
        end - from
    }

    fn row(&mut self, end: End) -> Parsed {
        let mut out = Parsed {
            row: vec![],
            starts: vec![],
        };
        while let Some(el) = self.els.get(self.at) {
            let from = self.at;
            let c = match el {
                El::Ch(c) => *c,
                El::Node(node) => {
                    self.at += 1;
                    out.push(from, node.clone());
                    continue;
                }
            };
            let is_sign = matches!(c, '+' | '-') && out.row.is_empty();
            match end {
                End::Term if matches!(c, ' ' | ')' | ']' | '/') => break,
                End::Term if is_operator(c) && !is_sign => break,
                End::Term if ends_term(c) && !self.is_in_decimal() => break,
                End::Bracket if matches!(c, ')' | ']') => break,
                End::Brace if c == '}' => break,
                _ => {}
            }
            match c {
                '^' | '_' => {
                    self.at += 1;
                    let row = self.exponent();
                    out.script(from, c, row);
                }
                '/' => self.fraction(from, &mut out),
                '(' | '[' if self.depth <= DEEPEST => {
                    let fence = self.bracket(c);
                    out.push(from, Node::Fence(fence));
                }
                '\\' if self
                    .char_at(from + 1)
                    .is_some_and(|c| c.is_ascii_alphabetic()) =>
                {
                    let code: Vec<char> = (from..from + LONGEST_COMMAND)
                        .map_while(|i| self.char_at(i))
                        .collect();
                    let len = raw_command(&code);
                    let command: String = code[..len].iter().collect();
                    let known = parse_latex(&command)
                        .filter(|row| row.len() == 1 && read_all(&command).is_some());
                    self.at += if known.is_some() { len } else { 1 };
                    let node = known.and_then(|mut row| row.pop());
                    out.push(from, node.unwrap_or(Node::Char('\\')));
                }
                c if c.is_alphabetic() => self.letters(&mut out),
                c => {
                    let next = self.char_at(from + 1);
                    let together = self.keep_apart != Some(from + 1);
                    let both = next.filter(|_| together).and_then(|next| pair(c, next));
                    self.at += if both.is_some() { 2 } else { 1 };
                    let one = if c == '*' { typed_sym("*") } else { None };
                    out.push(from, both.or(one).map_or(Node::Char(c), Node::Sym));
                }
            }
        }
        out
    }

    fn is_in_decimal(&self) -> bool {
        let is_digit = |at: usize| self.char_at(at).is_some_and(|c| c.is_ascii_digit());
        self.char_at(self.at) == Some('.') && is_digit(self.at + 1)
    }

    fn letters(&mut self, out: &mut Parsed) {
        let from = self.at;
        let mut len = self.run(from, char::is_alphabetic);
        let word: Vec<char> = (from..from + len).filter_map(|i| self.char_at(i)).collect();
        let is_root = word.ends_with(&['s', 'q', 'r', 't'])
            && self.depth <= DEEPEST
            && self.char_at(from + len) == Some('(')
            && self.keep_apart != Some(from + len);
        if is_root {
            len -= 4;
        }
        let mut at = from;
        for node in segment(&word[..len], out.row.is_empty()) {
            let typed = if let Node::Sym(sym) = &node {
                sym.typed.len()
            } else {
                1
            };
            out.push(at, node);
            at += typed;
        }
        self.at = from + len;
        if is_root {
            self.at += 4;
            let body = self.bracket('(').body;
            out.push(at, Node::Root(body));
        }
    }

    fn bracket(&mut self, open: char) -> Fence {
        self.at += 1;
        self.depth += 1;
        let end = if open == '{' {
            End::Brace
        } else {
            End::Bracket
        };
        let body = self.row(end).row;
        self.depth -= 1;
        let close = self.char_at(self.at);
        self.at += usize::from(close.is_some());
        Fence {
            close,
            ..Fence::open(open, body)
        }
    }

    fn exponent(&mut self) -> Row {
        let mut out = vec![];
        if let Some(sign @ ('+' | '-')) = self.char_at(self.at) {
            self.at += 1;
            out.push(Node::Char(sign));
        }
        if out.is_empty()
            && self.depth <= DEEPEST
            && let Some(open @ ('(' | '{')) = self.char_at(self.at)
        {
            return without_group(vec![Node::Fence(self.bracket(open))]);
        }
        if out.is_empty() && self.char_at(self.at) == Some('*') {
            self.at += 1;
            return typed_sym("*").map(Node::Sym).into_iter().collect();
        }
        if out.is_empty()
            && let Some(El::Node(node)) = self.els.get(self.at)
        {
            self.at += 1;
            return without_group(vec![node.clone()]);
        }
        let run = self.run(self.at, |c| is_letter(c) || c == '.');
        let part = &self.els[self.at..self.at + run];
        self.at += run;
        out.extend(parse_typed(part, None).row);
        out
    }

    fn fraction(&mut self, from: usize, out: &mut Parsed) {
        self.at += 1;
        let num = out.row.iter().rev().take_while(|n| n.is_operand()).count();
        if num == 0 {
            out.push(from, Node::Char('/'));
            return;
        }
        let at = out.row.len() - num;
        let from = out.starts[at];
        let num = without_group(out.row.split_off(at));
        out.starts.truncate(at);
        let den = without_group(self.row(End::Term).row);
        out.push(from, Node::Frac(num, den));
    }
}

fn apart(node: Node) -> Row {
    let signs = |text: &str| -> Row { text.chars().map(Node::Char).collect() };
    match node {
        Node::Frac(num, den) => [num, signs("/"), den].concat(),
        Node::Root(body) => [signs("sqrt("), body, signs(")")].concat(),
        Node::Fence(fence) => {
            let close = fence.close.map(Node::Char).into_iter().collect();
            [vec![Node::Char(fence.open)], fence.body, close].concat()
        }
        Node::Group(body) => [signs("("), body, signs(")")].concat(),
        Node::Script { sub, sup } => {
            let slot = |sign: &str, row: Option<Row>| {
                row.map_or(vec![], |row| [signs(sign), row].concat())
            };
            [slot("_", sub), slot("^", sup)].concat()
        }
        node => vec![node],
    }
}

impl Parsed {
    fn push(&mut self, from: usize, node: Node) {
        if node.depth() > DEEPEST {
            let typed = apart(node);
            self.starts.extend(typed.iter().map(|_| from));
            self.row.extend(typed);
            return;
        }
        self.starts.push(from);
        self.row.push(node);
    }

    fn script(&mut self, from: usize, sign: char, row: Row) {
        if let Some(Node::Script { sub, sup }) = self.row.last_mut() {
            let free = if sign == '_' { sub } else { sup };
            if free.is_none() && row.iter().all(|n| n.depth() < DEEPEST) {
                *free = Some(row);
                return;
            }
        }
        let (sub, sup) = if sign == '_' {
            (Some(row), None)
        } else {
            (None, Some(row))
        };
        self.push(from, Node::Script { sub, sup });
    }
}
