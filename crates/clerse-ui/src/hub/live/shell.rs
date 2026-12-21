//! Waiting's shell colouring (docs/artifact/menu.js `wtHl`, 371-394): comments, strings, `$vars`,
//! operators, flags, keywords and the command word (the first word of each step). Not a
//! parser, like the artifact's: heredoc bodies are coloured as shell too.
// ponytail: a hand port of the artifact's one regex; swap for a real tokenizer (tree-sitter-bash)
// if these colours mislead.

use crate::hub::model::{Tok, Tone};

/// menu.js `WT_KW`.
const KEYWORDS: [&str; 16] = [
    "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "until", "case",
    "esac", "function", "return", "exit",
];

/// Operators, longest first where one starts another (menu.js `WT_TOK` group 4).
const OPS: [&str; 10] = ["&&", "||", "2>&1", ">>", "<<-", "<<", "|", ";", ">", "<"];

/// One shell line as coloured runs. `lead`: the line starts a step, so its first word is a
/// command.
pub(super) fn line(text: &str, lead: bool) -> Vec<Tok> {
    let mut out: Vec<Tok> = vec![];
    let mut push = |text: &str, tone: Tone| {
        // Runs of one tone join, so a plain stretch is one run.
        if let Some(last) = out.last_mut()
            && last.tone == tone
        {
            last.text.push_str(text);
        } else {
            out.push(Tok {
                text: text.to_string(),
                tone,
            });
        }
    };
    let mut expect = lead;
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let c = rest.chars().next().expect("i is inside the text");
        if c.is_whitespace() {
            push(&rest[..c.len_utf8()], Tone::Plain);
            i += c.len_utf8();
            continue;
        }
        // A comment starts at a `#` that begins the line or follows a space.
        if c == '#'
            && text[..i]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace)
        {
            push(rest, Tone::Comment);
            break;
        }
        let (len, tone) = if c == '"' || c == '\'' {
            expect = false;
            (quoted(rest, c), Tone::Str)
        } else if let Some(len) = var(rest) {
            if rest.starts_with("$(") {
                expect = true;
            }
            (len, Tone::Var)
        } else if let Some(op) = OPS.iter().find(|op| rest.starts_with(**op)) {
            expect = matches!(*op, "&&" | "||" | "|" | ";");
            (op.len(), Tone::Op)
        } else {
            let len = word(rest);
            let w = &rest[..len];
            let tone = if KEYWORDS.contains(&w) {
                expect = w != "in";
                Tone::Keyword
            } else if expect && !w.contains('=') && w != ")" {
                expect = false;
                Tone::Command
            } else if w.starts_with('-') {
                Tone::Flag
            } else {
                Tone::Plain
            };
            (len, tone)
        };
        push(&rest[..len], tone);
        i += len;
    }
    out
}

/// A quoted string from its opening `q` to its closing one, or the line's end (`"` takes
/// backslash escapes, `'` does not).
fn quoted(rest: &str, q: char) -> usize {
    let mut esc = false;
    for (j, c) in rest.char_indices().skip(1) {
        if q == '"' && esc {
            esc = false;
        } else if q == '"' && c == '\\' {
            esc = true;
        } else if c == q {
            return j + 1;
        }
    }
    rest.len()
}

/// `${...}`, `$(` or `$name` at the start of `rest`.
fn var(rest: &str) -> Option<usize> {
    let after = rest.strip_prefix('$')?;
    if after.starts_with('{') {
        return Some(after.find('}').map_or(rest.len(), |j| j + 2));
    }
    if after.starts_with('(') {
        return Some(2);
    }
    let n = after
        .find(|c: char| !(c.is_ascii_alphanumeric() || "_?@#".contains(c)))
        .unwrap_or(after.len());
    (n > 0).then_some(n + 1)
}

/// A word: up to a space, the end, or where an operator, quote or `$(` / `${` starts (at least
/// one character).
fn word(rest: &str) -> usize {
    let mut chars = rest.char_indices();
    let first = chars.next().map_or(0, |(_, c)| c.len_utf8());
    for (j, c) in chars {
        let at = &rest[j..];
        if c.is_whitespace()
            || matches!(c, ';' | '|' | '>' | '<' | '"' | '\'')
            || at.starts_with("&&")
            || at.starts_with("$(")
            || at.starts_with("${")
        {
            return j;
        }
    }
    rest.len().max(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tones(text: &str) -> Vec<(String, Tone)> {
        line(text, true)
            .into_iter()
            .filter(|t| !t.text.trim().is_empty())
            .map(|t| (t.text.trim().to_string(), t.tone))
            .collect()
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
        // The text comes back whole, spaces and all.
        let s = "  a=1 b  'x y' #c";
        let back: String = line(s, false).into_iter().map(|t| t.text).collect();
        assert_eq!(back, s);
    }
}
