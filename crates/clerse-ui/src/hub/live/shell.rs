//! Waiting's shell colouring (docs/artifact/menu.js `wtHl`, 371-394): comments, strings, `$vars`,
//! operators, flags, keywords and the command word (the first word of each step).
//!
//! One pass over the whole command, which knows what it is in: a quote, a heredoc, a `$( )`, a `${ }`,
//! arithmetic. So what runs never looks like a comment or a string, however the lines are broken.

use std::collections::VecDeque;
use std::ops::Range;

use crate::hub::model::{Tok, Tone};

/// menu.js `WT_KW`.
const KEYWORDS: [&str; 16] = [
    "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "until", "case",
    "esac", "function", "return", "exit",
];

/// Operators, longest first where one starts another.
const OPS: [&str; 19] = [
    "&&", "||", "2>&1", "&>>", "&>", ">>", ">&", ">(", "<&", "<<<", "<<-", "<<", "<(", "|&", "|",
    ";", ">", "<", "&",
];

/// Operators that end a step: a command comes next.
const ENDS: [&str; 6] = ["&&", "||", "|&", "|", ";", "&"];

/// A command as coloured lines, one for each of its own.
pub(super) fn script(cmd: &str) -> Vec<Vec<Tok>> {
    let mut lines = vec![vec![]];
    for p in pieces(cmd) {
        push_lines(&mut lines, &cmd[p.at], p.tone);
    }
    lines
}

/// A command as coloured lines, one step per line (menu.js `/ (?=&&|\|\||\||;)/`): the steps after the
/// first indented two spaces.
pub(super) fn steps(cmd: &str) -> Vec<Vec<Tok>> {
    let mut lines = vec![vec![]];
    let mut parts = pieces(cmd).into_iter().peekable();
    while let Some(p) = parts.next() {
        let text = &cmd[p.at];
        let breaks = parts.peek().is_some_and(|next| next.new_step);
        match text.strip_suffix(' ').filter(|_| breaks) {
            Some(text) => {
                push_lines(&mut lines, text, p.tone);
                lines.push(vec![]);
                push_lines(&mut lines, "  ", Tone::Plain);
            }
            None => push_lines(&mut lines, text, p.tone),
        }
    }
    lines
}

/// `text` goes on at the end of `lines`. Runs of one tone join, so a plain stretch is one run.
fn push_lines(lines: &mut Vec<Vec<Tok>>, text: &str, tone: Tone) {
    for (n, part) in text.split('\n').enumerate() {
        if n > 0 {
            lines.push(vec![]);
        }
        let line = lines.last_mut().expect("one line at least");
        match line.last_mut() {
            _ if part.is_empty() => {}
            Some(last) if last.tone == tone => last.text.push_str(part),
            _ => line.push(Tok {
                text: part.into(),
                tone,
            }),
        }
    }
}

struct Piece {
    at: Range<usize>,
    tone: Tone,
    /// An operator that a line may break before.
    new_step: bool,
}

/// What a place in a command is in, inside of what is around it.
#[derive(Clone, Copy, PartialEq)]
enum In {
    /// `( )`, or as part of a word: `$( )`, `<( )`.
    Sub { word: bool },
    /// `case` to `esac`, where a `)` ends a pattern.
    Case,
    /// `" "`.
    Quote,
    /// Backticks.
    Tick,
    /// `${ }`.
    Brace,
    /// `(( ))`, with this many `(` open in it.
    Math(u32),
    /// The text of a heredoc.
    Doc,
}

/// A heredoc whose text starts at the next line.
struct Heredoc {
    end: String,
    /// `<<-`: its last line may be indented with tabs.
    tabs: bool,
    /// Its delimiter is quoted: nothing in it runs.
    literal: bool,
}

/// A heredoc's text that is being read.
struct Doc {
    text_end: usize,
    /// Where its last line, the delimiter, ends.
    end: usize,
    /// What is around it: this many of [`Scan::stack`].
    depth: usize,
    /// The heredocs of the same line that come after it.
    rest: VecDeque<Heredoc>,
}

struct Scan<'a> {
    text: &'a str,
    i: usize,
    out: Vec<Piece>,
    stack: Vec<In>,
    docs: Vec<Doc>,
    pending: VecDeque<Heredoc>,
    /// How many quotes and heredocs, and how many backticks, are in `stack`.
    quotes: usize,
    ticks: usize,
    /// The next word is a command.
    expect: bool,
    /// No word is open: a `#` starts a comment.
    fresh: bool,
}

/// `text` in coloured pieces, without a gap.
fn pieces(text: &str) -> Vec<Piece> {
    let mut s = Scan {
        text,
        i: 0,
        out: vec![],
        stack: vec![],
        docs: vec![],
        pending: VecDeque::new(),
        quotes: 0,
        ticks: 0,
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

    fn take(&mut self, len: usize, tone: Tone) {
        let at = self.i..self.i + len;
        self.i = at.end;
        self.out.push(Piece {
            at,
            tone,
            new_step: false,
        });
    }

    fn push(&mut self, new: In) {
        self.quotes += usize::from(matches!(new, In::Quote | In::Doc));
        self.ticks += usize::from(new == In::Tick);
        self.stack.push(new);
    }

    fn pop(&mut self) {
        let old = self.stack.pop();
        self.quotes -= usize::from(matches!(old, Some(In::Quote | In::Doc)));
        self.ticks -= usize::from(old == Some(In::Tick));
    }

    /// What is taken next is a part of a word, which is no command any more.
    fn word_goes_on(&mut self) {
        (self.expect, self.fresh) = (false, false);
    }

    /// What is taken next is where a command starts.
    fn command_starts(&mut self) {
        (self.expect, self.fresh) = (true, true);
    }

    /// `$(`, `$((`, `${` or a backtick, which stand for the same in a quote as outside.
    fn substitution(&mut self) -> bool {
        let rest = self.rest();
        let (new, len) = if rest.starts_with("$((") {
            (In::Math(0), 3)
        } else if rest.starts_with("$(") {
            (In::Sub { word: true }, 2)
        } else if rest.starts_with("${") {
            (In::Brace, 2)
        } else if rest.starts_with('`') {
            (In::Tick, 1)
        } else {
            return false;
        };
        self.take(len, Tone::Var);
        if new == In::Tick && self.ticks > 0 {
            // It closes the open one, and what was left open in it.
            while self.stack.last() != Some(&In::Tick) && self.stack.last() != Some(&In::Doc) {
                self.pop();
            }
            if self.stack.last() == Some(&In::Tick) {
                self.pop();
            }
            self.word_goes_on();
            return true;
        }
        self.push(new);
        match new {
            In::Brace | In::Math(_) => self.word_goes_on(),
            _ => self.command_starts(),
        }
        true
    }

    /// In a quote, a heredoc or a `${ }`: text, but for what is run in it.
    fn in_text(&mut self) {
        let inside = *self.stack.last().expect("it is in one");
        let tone = match inside {
            In::Brace => Tone::Var,
            _ => Tone::Str,
        };
        let rest = self.rest();
        match rest.as_bytes()[0] {
            b'"' if inside == In::Quote => {
                self.take(1, tone);
                self.pop();
                return self.word_goes_on();
            }
            b'"' if inside == In::Brace => {
                self.take(1, Tone::Str);
                return self.push(In::Quote);
            }
            b'\'' if inside == In::Brace => {
                let len = literal(rest);
                return self.take(len, Tone::Str);
            }
            b'}' if inside == In::Brace => {
                self.take(1, tone);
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
        self.take(len, tone);
    }

    fn in_command(&mut self) {
        if self.substitution() {
            return;
        }
        let rest = self.rest();
        let c = rest.chars().next().expect("there is more");
        let math = matches!(self.stack.last(), Some(In::Math(_)));
        if c == '\n' {
            self.take(1, Tone::Plain);
            if !math {
                self.command_starts();
                self.start_doc();
            }
        } else if c.is_whitespace() || rest.starts_with("\\\n") {
            let len = if c == '\\' { 2 } else { c.len_utf8() };
            self.take(len, Tone::Plain);
            self.fresh = true;
        } else if c == '#' && self.fresh && !math {
            let ends = |c| c == '\n' || c == '`' && self.ticks > 0;
            let len = rest.find(ends).unwrap_or(rest.len());
            self.take(len, Tone::Comment);
        } else if c == '"' {
            self.take(1, Tone::Str);
            self.push(In::Quote);
        } else if c == '\'' {
            let len = literal(rest);
            self.take(len, Tone::Str);
            self.word_goes_on();
        } else if rest.starts_with("$'") {
            let len = 1 + escaped(&rest[1..]);
            self.take(len, Tone::Str);
            self.word_goes_on();
        } else if let Some(len) = var(rest) {
            self.take(len, Tone::Var);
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
                self.take(1, Tone::Plain);
            }
            (Some(In::Math(open)), false) if *open > 0 => {
                *open -= 1;
                self.take(1, Tone::Plain);
            }
            (Some(In::Math(_)), false) => {
                self.take(1 + usize::from(double), Tone::Plain);
                self.pop();
                self.word_goes_on();
            }
            (_, true) if double && self.expect => {
                self.take(2, Tone::Plain);
                self.push(In::Math(0));
                self.word_goes_on();
            }
            (_, true) => {
                self.take(1, Tone::Plain);
                self.push(In::Sub { word: false });
                self.command_starts();
            }
            (Some(In::Sub { word }), false) => {
                let word = *word;
                self.take(1, Tone::Plain);
                self.pop();
                (self.expect, self.fresh) = (!word, !word);
            }
            (_, false) => {
                self.take(1, Tone::Plain);
                self.command_starts();
            }
        }
    }

    fn operator(&mut self, op: &str, math: bool) {
        let after = &self.rest()[op.len()..];
        let doc = match op {
            "<<" | "<<-" if !math => delimiter(after, op == "<<-"),
            _ => None,
        };
        self.take(op.len(), Tone::Op);
        let ends = ENDS.contains(&op) && !math;
        if let Some(p) = self.out.last_mut() {
            p.new_step = ends && op != "&" && self.quotes == 0;
        }
        self.pending.extend(doc);
        (self.expect, self.fresh) = (ends, true);
        if op.ends_with('(') && !math {
            self.push(In::Sub { word: true });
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
        let (tone, expect) = if KEYWORDS.contains(&w) || brace {
            (Tone::Keyword, w != "in")
        } else if expect && !w.contains('=') {
            (Tone::Command, false)
        } else if w.starts_with('-') {
            (Tone::Flag, expect)
        } else {
            (Tone::Plain, expect)
        };
        self.take(len, tone);
        (self.expect, self.fresh) = (expect, false);
        if starts_case {
            self.push(In::Case);
        } else if ends_case {
            self.pop();
        }
    }

    /// The line with a `<<` is over: the text of its heredoc starts here.
    fn start_doc(&mut self) {
        let Some(new) = self.pending.pop_front() else {
            return;
        };
        let in_sub = self.stack.iter().any(|i| matches!(i, In::Sub { .. }));
        let rest = self.rest();
        let (mut text_end, mut end, mut at) = (rest.len(), rest.len(), 0);
        for line in rest.split_inclusive('\n') {
            let bare = line.strip_suffix('\n').unwrap_or(line);
            let word = if new.tabs {
                bare.trim_start_matches('\t')
            } else {
                bare
            };
            let last = word == new.end
                || in_sub && (word.strip_prefix(&new.end)).is_some_and(|w| w.starts_with(')'));
            if last {
                text_end = at;
                end = at + (bare.len() - word.len()) + new.end.len();
                break;
            }
            at += line.len();
        }
        if new.literal && text_end > 0 {
            self.take(text_end, Tone::Str);
            (text_end, end) = (0, end - text_end);
        }
        let doc = Doc {
            text_end: self.i + text_end,
            end: self.i + end,
            depth: self.stack.len(),
            rest: std::mem::take(&mut self.pending),
        };
        self.docs.push(doc);
        self.push(In::Doc);
    }

    /// All that was left open in the heredoc ends with it.
    fn end_doc(&mut self) {
        let doc = self.docs.pop().expect("one ends");
        while self.stack.len() > doc.depth {
            self.pop();
        }
        self.pending = doc.rest;
        if doc.end > self.i {
            self.take(doc.end - self.i, Tone::Plain);
        }
        self.command_starts();
        if !self.pending.is_empty() && self.rest().starts_with('\n') {
            self.take(1, Tone::Plain);
            self.start_doc();
        }
    }
}

/// `'...'` from its first quote to its last, or the end.
fn literal(rest: &str) -> usize {
    rest[1..].find('\'').map_or(rest.len(), |j| j + 2)
}

/// The same with backslash escapes, as in `$'...'`.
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

/// `$name` at the start of `rest`.
fn var(rest: &str) -> Option<usize> {
    let after = rest.strip_prefix('$')?;
    let n = after
        .find(|c: char| !(c.is_ascii_alphanumeric() || "_?@#".contains(c)))
        .unwrap_or(after.len());
    (n > 0).then_some(n + 1)
}

/// The heredoc whose delimiter is the first word of `after`.
fn delimiter(after: &str, tabs: bool) -> Option<Heredoc> {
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
    (literal || !end.is_empty()).then_some(Heredoc { end, tabs, literal })
}

/// A word: up to a space, the end, or where an operator, a quote or a substitution starts (at least one
/// character). A backslash takes the next character with it.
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

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn tones(text: &str) -> Vec<(String, Tone)> {
        script(text)
            .into_iter()
            .flatten()
            .filter(|t| !t.text.trim().is_empty())
            .map(|t| (t.text.trim().to_string(), t.tone))
            .collect()
    }

    fn of(text: &str, tone: Tone) -> Vec<String> {
        let all = tones(text).into_iter().filter(|(_, t)| *t == tone);
        all.map(|(text, _)| text).collect()
    }

    #[test]
    fn a_command_line_colours_like_the_artifact() {
        use Tone::*;
        assert_eq!(
            tones(r#"grep -E "FAILED|panicked" 2>&1 | tee $LOG ; echo exit=$? # done"#),
            vec![
                ("grep".into(), Command),
                ("-E".into(), Flag),
                (r#""FAILED|panicked""#.into(), Str),
                ("2>&1".into(), Op),
                ("|".into(), Op),
                ("tee".into(), Command),
                ("$LOG".into(), Var),
                (";".into(), Op),
                ("echo".into(), Command),
                // A `$` inside a word stays in it (menu.js: only `$(` and `${` end a word).
                ("exit=$?".into(), Plain),
                ("# done".into(), Comment),
            ]
        );
    }

    #[test]
    fn keywords_and_substitutions_restart_the_command_word() {
        use Tone::*;
        assert_eq!(
            tones("for f in $(ls ${DIR}); do rm $f; done"),
            vec![
                ("for".into(), Keyword),
                ("f".into(), Command),
                ("in".into(), Keyword),
                ("$(".into(), Var),
                ("ls".into(), Command),
                ("${DIR}".into(), Var),
                (")".into(), Plain),
                (";".into(), Op),
                ("do".into(), Keyword),
                ("rm".into(), Command),
                ("$f".into(), Var),
                (";".into(), Op),
                ("done".into(), Keyword),
            ]
        );
    }

    /// In each of these `rm` runs, whatever stands before it.
    #[test]
    fn what_runs_is_never_a_comment_or_a_string() {
        for cmd in [
            r#"echo "a | # b"; rm x"#,
            r#"echo 'a ; # b' && rm x"#,
            "echo \"a\n# b\"; rm x",
            r"echo a\ # b; rm x",
            r#"echo \" a; rm x"#,
            r#"echo "\" # "; rm x"#,
            r"echo $'it\'s # b'; rm x",
            r#"echo "$(echo "a # b"; rm x)""#,
            r#"echo "${a:-"b # c"}"; rm x"#,
            r#"echo "${a:-'}" # '}"; rm x"#,
            "echo ${a#b} ${#a} $#; rm x",
            "echo a#b `echo c # d`; rm x",
            "echo $((16#ff << 2))\nrm x",
            "((a << 2))\nrm x",
            "cat <<< a\nrm x",
            "cat <<A\n# b \" ' \nA\nrm x",
            "cat <<'A' > f\n$(b \" \nA\nrm x",
            "cat <<-A\n\t\"\n\tA\nrm x",
            "cat <<A <<\"B C\"\n'\nA\n\"\nB C\nrm x",
            "cat <<A\n$(rm x)\nA\n",
            "echo \"$(cat <<A\n # \"\nA\n)\"; rm x",
            "echo $(cat <<A\n\"\nA); rm x",
            "case a in a) echo b;; esac; rm x",
            "echo \"$(case a in a) echo \"b # c\";; esac)\"; rm x",
            "sleep 1& rm x",
            "echo a \\\n # b\nrm x",
        ] {
            let runs = of(cmd, Tone::Command);
            assert!(runs.contains(&"rm".to_string()), "{cmd}: {:?}", tones(cmd));
        }
    }

    #[test]
    fn a_comment_ends_with_its_line_and_starts_only_where_a_word_could() {
        assert_eq!(of("a # b \" c\nd", Tone::Comment), ["# b \" c"]);
        assert_eq!(of("a;#b", Tone::Comment), ["#b"]);
        assert_eq!(of("(a)#b", Tone::Comment), ["#b"]);
        for none in ["a#b", "a\\ #b", "$(a)#b", "\"a\"#b", "${a}#b", "\"a #b\""] {
            assert_eq!(of(none, Tone::Comment), [""; 0], "{none}");
        }
    }

    #[test]
    fn a_step_starts_at_an_operator_and_not_at_one_in_a_string() {
        let lines = |cmd| -> Vec<String> {
            let text = |l: Vec<Tok>| l.into_iter().map(|t| t.text).collect();
            steps(cmd).into_iter().map(text).collect()
        };
        assert_eq!(
            lines(r#"echo "a | # b" && c 2>&1 | d; e"#),
            [r#"echo "a | # b""#, "  && c 2>&1", "  | d; e"]
        );
        assert_eq!(lines("a &"), ["a &"]);
    }

    proptest! {
        /// Nothing of a command is left out or doubled, however broken it is.
        #[test]
        fn the_text_comes_back_whole(parts in proptest::collection::vec(
            prop::sample::select(vec![
                "\"", "'", "`", "$(", "$((", "${", "}", "(", ")", "((", "))", "\\", "#", " ", "\n",
                "\t", "<<A", "<<-A", "<<'A'", "A", "\nA\n", ";", "|", "&", "<(", "$'", "case ", "esac",
                "in ", "é", "$x", "a=1",
            ]),
            0..40,
        )) {
            let cmd: String = parts.concat();
            let lines: Vec<String> = (script(&cmd).into_iter())
                .map(|l| l.into_iter().map(|t| t.text).collect())
                .collect();
            prop_assert_eq!(lines.join("\n"), &cmd[..]);
            let kept = |s: &str| s.replace([' ', '\n'], "");
            let steps: String = steps(&cmd).into_iter().flatten().map(|t| t.text).collect();
            prop_assert_eq!(kept(&steps), kept(&cmd));
        }
    }
}
