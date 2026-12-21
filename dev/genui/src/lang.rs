//! The UI language: a fenced ```` ```ui ```` block of `name = Expression` lines inside ordinary
//! markdown (the shape of OpenUI Lang: positional args, forward references, `root` first).
//!
//! The whole reply is parsed again on every delta (a few KB, microseconds), so there is no parser
//! state to get out of step. Input is always possibly cut: whatever is open at the end is closed,
//! and each value says whether it was `done`, so builders can hold back what would flicker.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str {
        s: String,
        done: bool,
    },
    List {
        items: Vec<Value>,
        done: bool,
    },
    Call {
        name: String,
        args: Vec<Value>,
        done: bool,
    },
    Ref(String),
}

impl Value {
    pub fn str(&self) -> Option<&str> {
        match self {
            Value::Str { s, .. } => Some(s),
            _ => None,
        }
    }
    /// Text of any scalar, as a cell or label shows it.
    pub fn text(&self) -> String {
        match self {
            Value::Str { s, .. } | Value::Ref(s) => s.clone(),
            Value::Num(n) => num(*n),
            Value::Bool(b) => if *b { "yes" } else { "no" }.into(),
            Value::Call { name, args, .. } => {
                let a: Vec<String> = args.iter().map(Value::text).collect();
                format!("{name}({})", a.join(", "))
            }
            Value::List { items, .. } => {
                items.iter().map(Value::text).collect::<Vec<_>>().join(", ")
            }
            Value::Null => String::new(),
        }
    }
    pub fn list(&self) -> &[Value] {
        match self {
            Value::List { items, .. } => items,
            _ => &[],
        }
    }
    pub fn done(&self) -> bool {
        match self {
            Value::Str { done, .. } | Value::List { done, .. } | Value::Call { done, .. } => *done,
            _ => true,
        }
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            // "42 ms", "1,200", "$3.50"
            Value::Str { s, done: true } => {
                let t: String = s
                    .trim()
                    .trim_start_matches(['$', '€', '£', '~'])
                    .chars()
                    .filter(|c| *c != ',')
                    .collect();
                let end = t
                    .char_indices()
                    .find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || (*i == 0 && *c == '-')))
                    .map_or(t.len(), |(i, _)| i);
                t[..end].parse().ok()
            }
            _ => None,
        }
    }
}

/// A number the way a person writes it: no float dust, thousands separated.
pub fn num(n: f64) -> String {
    if !n.is_finite() {
        return "–".into();
    }
    let r = if n.abs() >= 100. {
        (n * 10.).round() / 10.
    } else {
        (n * 1000.).round() / 1000.
    };
    let s = format!("{r}");
    let (neg, s) = s
        .strip_prefix('-')
        .map_or((false, s.as_str()), |x| (true, x));
    let (int, frac) = s.split_once('.').map_or((s, None), |(a, b)| (a, Some(b)));
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) && int.len() > 4 {
            out.push(',');
        }
        out.push(c);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    if neg && out != "0" {
        format!("-{out}")
    } else {
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub name: String,
    pub value: Value,
    pub done: bool,
    /// Its source, shown as plain text when nothing can draw it.
    pub src: String,
}

#[derive(Debug, Clone, Default)]
pub struct Doc {
    pub stmts: Vec<Stmt>,
    index: HashMap<String, usize>,
    /// The fence is closed, or the reply ended.
    pub done: bool,
}

impl Doc {
    pub fn get(&self, name: &str) -> Option<&Stmt> {
        self.index.get(name).map(|i| &self.stmts[*i])
    }
}

#[derive(Debug, Clone)]
pub enum Block {
    Markdown(String),
    Ui(Doc),
}

/// Split a (partial) reply into markdown and ui blocks. `ended`: no more text will come.
pub fn split(text: &str, ended: bool) -> Vec<Block> {
    let mut out = Vec::new();
    let mut md = String::new();
    let mut ui: Option<String> = None;
    let mut other_fence = false;
    let mut lines = text.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let t = line.trim();
        let last = lines.peek().is_none() && !line.ends_with('\n') && !ended;
        if let Some(src) = &mut ui {
            if t.starts_with("```") {
                out.push(Block::Ui(parse(src, true)));
                ui = None;
            } else if !(last && !t.is_empty() && "```".starts_with(t)) {
                src.push_str(line);
            }
        } else if !other_fence && (t == "```ui" || t == "``` ui" || t == "```genui") {
            if last {
                continue; // could still become "```uiua"
            }
            if !md.trim().is_empty() {
                out.push(Block::Markdown(std::mem::take(&mut md)));
            }
            md.clear();
            ui = Some(String::new());
        } else if last && !other_fence && t.starts_with('`') && "```ui".starts_with(t) {
            // A fence being typed: hold it back rather than flash it as text.
        } else {
            if t.starts_with("```") {
                other_fence = !other_fence;
            }
            md.push_str(line);
        }
    }
    if let Some(src) = ui {
        out.push(Block::Ui(parse(&src, ended)));
    } else if !md.trim().is_empty() {
        out.push(Block::Markdown(md));
    }
    out
}

/// Parse a ui block. `ended`: the block is complete.
pub fn parse(src: &str, ended: bool) -> Doc {
    let mut doc = Doc {
        done: ended,
        ..Doc::default()
    };
    for s in statements(src) {
        let raw = s.text.trim();
        if raw.is_empty() || raw.starts_with("//") || raw.starts_with('#') {
            continue;
        }
        let complete = s.closed || ended;
        let (name, expr) = match assignment(raw) {
            Some(x) => x,
            // A name still being typed. Nothing to draw yet.
            None if !complete => continue,
            // A bare expression draws under its own number.
            None => (format!("_{}", doc.stmts.len()), raw),
        };
        let mut p = Parser {
            c: expr.chars().collect(),
            i: 0,
            complete,
        };
        let value = p.value(0).unwrap_or(Value::Null);
        p.ws();
        // Left-over text after a complete expression: not something we understand.
        let value = if complete && p.i < p.c.len() {
            Value::Null
        } else {
            value
        };
        let stmt = Stmt {
            name: name.clone(),
            value,
            done: complete,
            src: raw.to_string(),
        };
        match doc.index.get(&name) {
            Some(i) => doc.stmts[*i] = stmt,
            None => {
                doc.index.insert(name, doc.stmts.len());
                doc.stmts.push(stmt);
            }
        }
    }
    doc
}

struct Raw<'a> {
    text: &'a str,
    closed: bool,
}

/// Cut at newlines that are outside strings and brackets. A bracket left open by mistake would
/// swallow everything after it, so a line that starts a new `name = X` always starts a statement.
fn statements(src: &str) -> Vec<Raw<'_>> {
    let mut out = Vec::new();
    let (mut start, mut depth, mut quote, mut esc) = (0, 0i32, false, false);
    for (i, ch) in src.char_indices() {
        if quote {
            match ch {
                _ if esc => esc = false,
                '\\' => esc = true,
                '"' => quote = false,
                '\n' if starts_statement(&src[i + 1..]) => {
                    out.push(Raw {
                        text: &src[start..i],
                        closed: true,
                    });
                    (start, depth, quote) = (i + 1, 0, false);
                }
                _ => {}
            }
            continue;
        }
        match ch {
            '"' => quote = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '\n' if depth <= 0 || starts_statement(&src[i + 1..]) => {
                out.push(Raw {
                    text: &src[start..i],
                    closed: true,
                });
                (start, depth) = (i + 1, 0);
            }
            _ => {}
        }
    }
    out.push(Raw {
        text: &src[start..],
        closed: false,
    });
    out
}

fn starts_statement(rest: &str) -> bool {
    let line = rest.lines().next().unwrap_or("");
    !line.starts_with([' ', '\t'])
        && assignment(line).is_some_and(|(_, e)| {
            e.starts_with(|c: char| c.is_ascii_uppercase()) && e.contains('(')
        })
}

fn assignment(s: &str) -> Option<(String, &str)> {
    let (name, expr) = s.split_once('=')?;
    let name = name.trim().trim_start_matches('$');
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        && !name.starts_with(|c: char| c.is_ascii_digit());
    ok.then(|| (name.to_string(), expr.trim_start()))
}

const MAX_DEPTH: usize = 24;

struct Parser {
    c: Vec<char>,
    i: usize,
    complete: bool,
}

impl Parser {
    fn ws(&mut self) {
        while self.c.get(self.i).is_some_and(|c| c.is_whitespace()) {
            self.i += 1;
        }
    }
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }
    /// `None`: nothing (or nothing trustworthy yet) here.
    fn value(&mut self, depth: usize) -> Option<Value> {
        self.ws();
        if depth > MAX_DEPTH {
            self.i = self.c.len();
            return None;
        }
        match self.peek()? {
            '"' => Some(self.string()),
            '[' => {
                self.i += 1;
                let (items, done) = self.items(']', depth);
                Some(Value::List { items, done })
            }
            c if c.is_ascii_digit() || c == '-' || c == '.' || c == '+' => self.number(),
            c if c.is_alphabetic() || c == '_' || c == '$' => self.word(depth),
            _ => None,
        }
    }
    fn string(&mut self) -> Value {
        self.i += 1;
        let mut s = String::new();
        while let Some(c) = self.peek() {
            self.i += 1;
            match c {
                '"' => return Value::Str { s, done: true },
                '\\' => match self.peek() {
                    Some('n') => {
                        s.push('\n');
                        self.i += 1;
                    }
                    Some('t') => {
                        s.push(' ');
                        self.i += 1;
                    }
                    Some(e) => {
                        s.push(e);
                        self.i += 1;
                    }
                    None => {}
                },
                c => s.push(c),
            }
        }
        Value::Str {
            s,
            done: self.complete,
        }
    }
    fn number(&mut self) -> Option<Value> {
        let start = self.i;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E' | '_'))
        {
            self.i += 1;
        }
        // Cut right after a digit: more digits may come, and a bar must not jump 4 -> 42.
        if self.i == self.c.len() && !self.complete {
            return None;
        }
        let s: String = self.c[start..self.i]
            .iter()
            .filter(|c| **c != '_')
            .collect();
        s.parse().ok().map(Value::Num)
    }
    fn word(&mut self, depth: usize) -> Option<Value> {
        let start = self.i;
        self.i += 1;
        while self
            .peek()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-')
        {
            self.i += 1;
        }
        let w: String = self.c[start..self.i].iter().collect();
        if self.peek() == Some('(') {
            self.i += 1;
            let (args, done) = self.items(')', depth);
            return Some(Value::Call {
                name: w,
                args,
                done,
            });
        }
        if self.i == self.c.len() && !self.complete {
            return None;
        }
        Some(match w.as_str() {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            "null" | "None" | "nil" => Value::Null,
            _ => Value::Ref(w.trim_start_matches('$').to_string()),
        })
    }
    fn items(&mut self, close: char, depth: usize) -> (Vec<Value>, bool) {
        let mut items = Vec::new();
        loop {
            self.ws();
            match self.peek() {
                None => return (items, self.complete),
                Some(c) if c == close => {
                    self.i += 1;
                    return (items, true);
                }
                Some(',') => self.i += 1,
                Some(_) => {
                    // `label: value` / `label=value`: the name is dropped, the position counts.
                    let at = self.i;
                    let before = items.len();
                    if let Some(v) = self.value(depth + 1) {
                        self.ws();
                        if matches!(v, Value::Ref(_)) && matches!(self.peek(), Some(':' | '=')) {
                            self.i += 1;
                            continue;
                        }
                        items.push(v);
                    }
                    if self.i == at && items.len() == before {
                        self.i += 1; // a character we don't know: step over it
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: &str) -> Value {
        Value::Str {
            s: x.into(),
            done: true,
        }
    }

    #[test]
    fn statements_and_forward_references() {
        let d = parse(
            "root = Col([a, b])\na = Text(\"hi, (there)\")\nb = Stat(\"n\", -4.5, true)\n",
            true,
        );
        assert_eq!(d.stmts.len(), 3);
        assert_eq!(
            d.get("b").unwrap().value,
            Value::Call {
                name: "Stat".into(),
                args: vec![s("n"), Value::Num(-4.5), Value::Bool(true)],
                done: true
            }
        );
        let Value::Call { args, .. } = &d.get("root").unwrap().value else {
            panic!()
        };
        assert_eq!(
            args[0].list(),
            [Value::Ref("a".into()), Value::Ref("b".into())]
        );
    }

    #[test]
    fn a_cut_number_or_name_is_held_back_and_a_cut_string_is_shown() {
        let d = parse("a = Bar(\"T\", [1, 4", false);
        let Value::Call { args, done, .. } = &d.get("a").unwrap().value else {
            panic!()
        };
        assert_eq!(args[1].list(), [Value::Num(1.)]);
        assert!(!done && !args[1].done());
        let d = parse("a = Text(\"hel", false);
        let Value::Call { args, .. } = &d.get("a").unwrap().value else {
            panic!()
        };
        assert_eq!(
            args[0],
            Value::Str {
                s: "hel".into(),
                done: false
            }
        );
    }

    #[test]
    fn an_unclosed_bracket_does_not_swallow_the_next_statement() {
        let d = parse(
            "a = Row([b, c\nb = Text(\"x\")\nc = Text(\"y\n\nd = Text(\"z\")",
            true,
        );
        assert!(d.get("b").is_some() && d.get("c").is_some() && d.get("d").is_some());
    }

    #[test]
    fn fences_split_and_a_half_typed_fence_is_not_text() {
        assert_eq!(split("hello\n``", false).len(), 1);
        let b = split("hello\n``", false);
        assert!(matches!(&b[0], Block::Markdown(m) if m == "hello\n"));
        let b = split("hi\n```ui\na = Text(\"x\")\n```\nbye", true);
        assert_eq!(b.len(), 3);
        let b = split("```rust\n```ui\n", true);
        assert!(matches!(&b[0], Block::Markdown(_)));
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(num(12345.), "12,345");
        assert_eq!(num(0.1 + 0.2), "0.3");
        assert_eq!(num(-1500.), "-1500");
        assert_eq!(s("1,200 ms").num(), Some(1200.));
    }
}
