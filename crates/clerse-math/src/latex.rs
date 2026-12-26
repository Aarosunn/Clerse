use crate::node::{DEEPEST, Fence, Node, Row, latex_sym};

const CALLS_PER_LEVEL: usize = 2;

pub fn to_latex(row: &[Node]) -> String {
    let mut out = String::new();
    write_row(row, &mut out);
    out
}

fn write_row(row: &[Node], out: &mut String) {
    let mut after_script = false;
    for (i, node) in row.iter().enumerate() {
        let piece = piece(node, after_script);
        let begins_with_letter = piece.starts_with(|c: char| c.is_ascii_alphabetic());
        if begins_with_letter && ends_in_command(out) {
            out.push(' ');
        }
        out.push_str(&piece);
        after_script = matches!(node, Node::Script { .. })
            || (after_script && node.is_space() && i + 1 < row.len());
    }
}

fn ends_in_command(out: &str) -> bool {
    let name = out
        .rsplit(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or("");
    !name.is_empty() && out[..out.len() - name.len()].ends_with('\\')
}

fn piece(node: &Node, after_script: bool) -> String {
    match node {
        Node::Char(c) => match c {
            '{' | '}' | '$' | '%' | '#' | '&' | '_' => format!("\\{c}"),
            '^' => "\\^{}".into(),
            '~' => "\\sim".into(),
            '\\' => "\\backslash".into(),
            c => c.to_string(),
        },
        Node::Sym(sym) => sym.latex.into(),
        Node::Script { sub, sup } => {
            let mut out = String::from(if after_script { "{}" } else { "" });
            for (sign, slot) in [('_', sub), ('^', sup)] {
                if let Some(row) = slot {
                    out.push(sign);
                    out.push_str(&argument(row));
                }
            }
            out
        }
        Node::Frac(num, den) => format!("\\frac{{{}}}{{{}}}", to_latex(num), to_latex(den)),
        Node::Root(body) => format!("\\sqrt{{{}}}", to_latex(body)),
        Node::Fence(fence) => {
            let body = to_latex(&fence.body);
            match fence.close {
                _ if fence.hidden => body,
                Some(close) if node.is_tall() => {
                    format!("\\left{}{body}\\right{close}", fence.open)
                }
                Some(close) => format!("{}{body}{close}", fence.open),
                None => format!("{}{body}", fence.open),
            }
        }
        Node::Raw(code) => code.clone(),
    }
}

fn argument(row: &[Node]) -> String {
    let inner = to_latex(row);
    let is_one = matches!(row, [Node::Char(c)] if c.is_alphanumeric());
    if is_one {
        inner
    } else {
        format!("{{{inner}}}")
    }
}

pub fn parse_latex(code: &str) -> Option<Row> {
    let chars: Vec<char> = code.chars().collect();
    let mut parser = Parser {
        chars,
        at: 0,
        depth: 0,
    };
    let row = parser.row(End::Code)?;
    let is_whole = parser.at == parser.chars.len() && !row.is_empty();
    let is_too_deep = row.iter().any(|n| n.depth() > DEEPEST);
    (is_whole && !is_too_deep).then_some(row)
}

pub(crate) fn raw_command(chars: &[char]) -> usize {
    let mut parser = Parser {
        chars: chars.to_vec(),
        at: 0,
        depth: 0,
    };
    let _ = parser.command();
    parser.unknown(0);
    parser.at
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    Code,
    Brace,
    Right,
    Bracket,
}

struct Parser {
    chars: Vec<char>,
    at: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        self.at += usize::from(found);
        found
    }

    fn command_end(&self) -> usize {
        let letters = self.chars[self.at + 1..].iter();
        let name = letters.take_while(|c| c.is_ascii_alphabetic()).count();
        (self.at + 1 + name.max(1)).min(self.chars.len())
    }

    fn command(&mut self) -> String {
        let from = self.at;
        self.at = self.command_end();
        self.chars[from..self.at].iter().collect()
    }

    fn is_right(&self) -> bool {
        self.chars[self.at..self.command_end()]
            .iter()
            .eq(&['\\', 'r', 'i', 'g', 'h', 't'])
    }

    fn row(&mut self, end: End) -> Option<Row> {
        self.deeper(|p| p.row_inside(end))
    }

    fn deeper<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.depth > CALLS_PER_LEVEL * (DEEPEST + 1) {
            return None;
        }
        self.depth += 1;
        let found = read(self);
        self.depth -= 1;
        found
    }

    fn row_inside(&mut self, end: End) -> Option<Row> {
        let mut out: Row = vec![];
        let mut separated = false;
        while let Some(c) = self.peek() {
            match c {
                '}' => return (end != End::Code).then_some(out),
                ')' | ']' if end == End::Bracket => return Some(out),
                '\\' if matches!(end, End::Right | End::Bracket) && self.is_right() => {
                    return Some(out);
                }
                '{' if self.chars.get(self.at + 1) == Some(&'}') => {
                    self.at += 2;
                    separated = true;
                    continue;
                }
                '{' => {
                    let from = self.at;
                    let group = self.group()?;
                    if group.len() > 1 && self.is_before_script() {
                        let code = self.chars[from..self.at].iter().collect();
                        out.push(Node::Raw(code));
                        separated = false;
                        continue;
                    }
                    if matches!(group.last(), Some(Node::Fence(f)) if f.close.is_none()) {
                        return None;
                    }
                    out.extend(group);
                }
                '^' | '_' => {
                    self.at += 1;
                    let row = self.argument()?;
                    attach(&mut out, c, row, separated);
                }
                '\\' => self.after_command(&mut out)?,
                '(' | '[' => {
                    self.at += 1;
                    out.push(self.bracket(c)?);
                }
                c => {
                    self.at += 1;
                    out.push(Node::Char(c));
                }
            }
            separated = false;
        }
        matches!(end, End::Code | End::Bracket).then_some(out)
    }

    fn is_before_script(&self) -> bool {
        let mut rest = self.chars[self.at..].iter().skip_while(|c| **c == ' ');
        matches!(rest.next(), Some('^' | '_'))
    }

    fn group(&mut self) -> Option<Row> {
        self.at += 1;
        let row = self.row(End::Brace)?;
        self.eat('}').then_some(row)
    }

    fn argument(&mut self) -> Option<Row> {
        self.deeper(Self::argument_inside)
    }

    fn argument_inside(&mut self) -> Option<Row> {
        while self.peek() == Some(' ') {
            self.at += 1;
        }
        match self.peek()? {
            '{' => self.group(),
            '}' | '^' | '_' => None,
            '\\' => {
                let mut out = vec![];
                self.after_command(&mut out)?;
                Some(out)
            }
            c => {
                self.at += 1;
                Some(vec![Node::Char(c)])
            }
        }
    }

    fn bracket(&mut self, open: char) -> Option<Node> {
        let body = self.row(End::Bracket)?;
        let close = self.peek().filter(|c| matches!(c, ')' | ']'));
        self.at += usize::from(close.is_some());
        Some(Node::Fence(Fence {
            close,
            ..Fence::open(open, body)
        }))
    }

    fn after_command(&mut self, out: &mut Row) -> Option<()> {
        let from = self.at;
        let command = self.command();
        let node = match command.as_str() {
            "\\frac" | "\\dfrac" | "\\tfrac" => {
                let num = self.argument()?;
                Node::Frac(num, self.argument()?)
            }
            "\\sqrt" if self.peek() != Some('[') => Node::Root(self.argument()?),
            "\\left" => self.left(from)?,
            "\\right" => return None,
            "\\{" | "\\}" | "\\$" | "\\%" | "\\#" | "\\&" | "\\_" => {
                Node::Char(command.chars().nth(1)?)
            }
            "\\^" => {
                let _ = self.eat('{') && self.eat('}');
                Node::Char('^')
            }
            "\\sim" => Node::Char('~'),
            "\\backslash" => Node::Char('\\'),
            name => match latex_sym(name) {
                Some(sym) => Node::Sym(sym),
                None => self.unknown(from),
            },
        };
        let is_name = !node.is_structure() && command.len() > 2;
        out.push(node);
        if is_name {
            self.skip_name_end();
        }
        Some(())
    }

    fn skip_name_end(&mut self) {
        let next = self.chars.get(self.at + 1);
        if self.peek() == Some(' ') && next.is_some_and(char::is_ascii_alphabetic) {
            self.at += 1;
        }
    }

    fn left(&mut self, from: usize) -> Option<Node> {
        let open = self.peek().filter(|c| matches!(c, '(' | '['));
        if let Some(open) = open {
            self.at += 1;
            let body = self.row(End::Right)?;
            self.command();
            if let Some(close) = self.peek().filter(|c| matches!(c, ')' | ']')) {
                self.at += 1;
                return Some(Node::Fence(Fence::closed(open, close, body)));
            }
        }
        self.at = from;
        self.raw_until("\\left", "\\right")
    }

    fn raw_until(&mut self, open: &str, close: &str) -> Option<Node> {
        let from = self.at;
        let mut depth = 0;
        while self.at < self.chars.len() {
            if self.peek() != Some('\\') {
                self.at += 1;
                continue;
            }
            let command = self.command();
            if command == open {
                depth += 1;
            } else if command == close {
                depth -= 1;
                if depth == 0 {
                    if close == "\\end" {
                        self.skip_group();
                    } else if self.peek() == Some('\\') {
                        self.command();
                    } else {
                        self.at += usize::from(self.peek().is_some());
                    }
                    return Some(Node::Raw(self.chars[from..self.at].iter().collect()));
                }
            }
        }
        None
    }

    fn skip_group(&mut self) -> bool {
        let from = self.at;
        let mut depth = 0;
        while let Some(c) = self.peek() {
            match c {
                '\\' => self.at += 1,
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            self.at = (self.at + 1).min(self.chars.len());
            if depth <= 0 {
                break;
            }
        }
        if depth != 0 {
            self.at = from;
        }
        depth == 0
    }

    fn unknown(&mut self, from: usize) -> Node {
        let command: String = self.chars[from..self.at].iter().collect();
        if command == "\\begin" {
            let after = self.at;
            self.at = from;
            if let Some(raw) = self.raw_until("\\begin", "\\end") {
                return raw;
            }
            self.at = after;
        }
        if self.peek() == Some('[') {
            let close = self.chars[self.at..].iter().position(|c| *c == ']');
            self.at += close.map_or(0, |n| n + 1);
        }
        while self.peek() == Some('{') && self.skip_group() {}
        Node::Raw(self.chars[from..self.at].iter().collect())
    }
}

fn attach(out: &mut Row, sign: char, row: Row, separated: bool) {
    if !separated && let Some(Node::Script { sub, sup }) = out.last_mut() {
        let free = if sign == '_' { sub } else { sup };
        if free.is_none() {
            *free = Some(row);
            return;
        }
    }
    let (sub, sup) = if sign == '_' {
        (Some(row), None)
    } else {
        (None, Some(row))
    };
    out.push(Node::Script { sub, sup });
}
