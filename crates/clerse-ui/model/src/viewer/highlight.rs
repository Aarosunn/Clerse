use crate::canvas::scene::CodeLang;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tok {
    Plain,
    Comment,
    Str,
    Attr,
    Keyword,
    Macro,
    Type,
    Number,
    Heading,
    Prompt,
    Ok,
    Bad,
}

pub type Runs<'a> = Vec<(Tok, &'a str)>;

const KEYWORDS: &[&str] = &[
    "use", "pub", "struct", "impl", "fn", "let", "mut", "for", "in", "if", "else", "match",
    "return", "mod", "enum", "trait", "where", "as", "crate", "super", "self", "Self", "const",
    "static", "loop", "while",
];

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn push<'a>(runs: &mut Runs<'a>, line: &'a str, from: usize, to: usize, tok: Tok) {
    if from < to {
        runs.push((tok, &line[from..to]));
    }
}

pub fn highlight(line: &str, lang: CodeLang) -> Runs<'_> {
    match lang {
        CodeLang::Plain => vec![(Tok::Plain, line)],
        CodeLang::Markdown => markdown(line),
        CodeLang::Rust => rust(line),
    }
}

fn markdown(line: &str) -> Runs<'_> {
    let hashes = line.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        return vec![(Tok::Heading, line)];
    }
    let mut runs = vec![];
    let mut at = 0;
    while let Some(open) = line[at..].find('`').map(|i| i + at) {
        let Some(close) = line[open + 1..].find('`').map(|i| i + open + 1) else {
            break;
        };
        push(&mut runs, line, at, open, Tok::Plain);
        push(&mut runs, line, open, close + 1, Tok::Str);
        at = close + 1;
    }
    push(&mut runs, line, at, line.len(), Tok::Plain);
    runs
}

fn rust(line: &str) -> Runs<'_> {
    let mut runs = vec![];
    let mut plain_from = 0;
    let mut i = 0;
    macro_rules! coloured {
        ($from:expr, $to:expr, $tok:expr) => {{
            push(&mut runs, line, plain_from, $from, Tok::Plain);
            push(&mut runs, line, $from, $to, $tok);
            plain_from = $to;
            i = $to;
        }};
    }
    while i < line.len() {
        let rest = &line[i..];
        let c = rest.chars().next().unwrap_or(' ');
        if rest.starts_with("//") {
            coloured!(i, line.len(), Tok::Comment);
        } else if c == '"' {
            match string_end(rest) {
                Some(n) => coloured!(i, i + n, Tok::Str),
                None => i += 1,
            }
        } else if c == '#' {
            let open = if rest[1..].starts_with("![") {
                Some(3)
            } else if rest[1..].starts_with('[') {
                Some(2)
            } else {
                None
            };
            match open.and_then(|o| rest[o..].find(']').map(|n| o + n + 1)) {
                Some(n) => coloured!(i, i + n, Tok::Attr),
                None => i += 1,
            }
        } else if is_word(c) {
            let n = rest.find(|c: char| !is_word(c)).unwrap_or(rest.len());
            let word = &rest[..n];
            let first = word.as_bytes()[0];
            let tok = if KEYWORDS.contains(&word) {
                Some((n, Tok::Keyword))
            } else if rest[n..].starts_with('!')
                && (first.is_ascii_lowercase() || first == b'_')
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            {
                Some((n + 1, Tok::Macro))
            } else if first.is_ascii_uppercase() {
                Some((n, Tok::Type))
            } else if word.bytes().all(|b| b.is_ascii_digit()) {
                Some((n, Tok::Number))
            } else {
                None
            };
            match tok {
                Some((len, tok)) => coloured!(i, i + len, tok),
                None => i += n,
            }
        } else {
            i += c.len_utf8();
        }
    }
    push(&mut runs, line, plain_from, line.len(), Tok::Plain);
    runs
}

fn string_end(rest: &str) -> Option<usize> {
    let mut chars = rest.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '"' => return Some(i + 1),
            _ => {}
        }
    }
    None
}

pub fn output(line: &str) -> Runs<'_> {
    if line.starts_with('$') {
        return vec![(Tok::Prompt, line)];
    }
    let mut marks: Vec<(usize, usize)> = vec![];
    if let Some(at) = line.find("test result: ok.") {
        marks.push((at + "test result: ".len(), at + "test result: ok.".len()));
    }
    if line.ends_with("... ok") {
        marks.push((line.len() - 2, line.len()));
    }
    marks.sort_unstable();
    let mut runs = vec![];
    let mut at = 0;
    for (from, to) in marks {
        if from < at {
            continue;
        }
        push(&mut runs, line, at, from, Tok::Plain);
        push(&mut runs, line, from, to, Tok::Ok);
        at = to;
    }
    push(&mut runs, line, at, line.len(), Tok::Plain);
    if runs.is_empty() {
        runs.push((Tok::Plain, line));
    }
    runs
}

pub fn shell_output(line: &str) -> Runs<'_> {
    let tick = line.find('\u{2713}').map(|at| (at, at + 3, Tok::Ok));
    let squiggle = || {
        let at = line.find("~~~")?;
        let n = line[at..].bytes().take_while(|b| *b == b'~').count();
        Some((at, at + n, Tok::Bad))
    };
    let word = line.find("error").map(|at| (at, at + 5, Tok::Bad));
    let bad = match (word, squiggle()) {
        (Some(a), Some(b)) => Some(if a.0 < b.0 { a } else { b }),
        (a, b) => a.or(b),
    };
    let mut marks: Vec<_> = tick.into_iter().chain(bad).collect();
    marks.sort_unstable_by_key(|m| m.0);
    let mut runs = vec![];
    let mut at = 0;
    for (from, to, tok) in marks {
        push(&mut runs, line, at, from, Tok::Plain);
        push(&mut runs, line, from, to, tok);
        at = to;
    }
    push(&mut runs, line, at, line.len(), Tok::Plain);
    if runs.is_empty() {
        runs.push((Tok::Plain, line));
    }
    runs
}

#[cfg(test)]
mod tests;
