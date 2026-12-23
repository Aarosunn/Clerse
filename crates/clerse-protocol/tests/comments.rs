//! The rules for comments, over all of our code.

use std::path::{Path, PathBuf};

/// Matched in any case, as whole words.
const EXCUSES: [&str; 14] = [
    "at worst",
    "cannot happen",
    "ceiling",
    "fine for",
    "for now",
    "good enough",
    "harmless",
    "in practice",
    "last wins",
    "not worth",
    "on purpose",
    "ponytail",
    "rare",
    "workaround",
];
/// Matched as they stand here: "todo" is also a step of a plan.
const NOTES: [&str; 2] = ["TODO", "FIXME"];
const MAX_BLOCK: usize = 3;
const MAX_MODULE_DOC: usize = 8;

const WHAT_TO_DO: &str = "\
An excuse: fix the code it excuses, or put the outside reason into an ADR and link it.
Dead code: remove it.
A long comment: say it with names and types, or move it to the ADR or spec it belongs to and link that.";

#[derive(Debug)]
struct Block {
    line: usize,
    /// `//`, `///`, `//!` or `/*`; for a script what begins its comments.
    marker: &'static str,
    /// No code stands on its lines.
    alone: bool,
    lines: Vec<String>,
}

fn add(blocks: &mut Vec<Block>, new: Block) {
    let follows = |last: &&mut Block| {
        last.alone
            && new.alone
            && last.marker == new.marker
            && last.line + last.lines.len() == new.line
    };
    match blocks.last_mut().filter(follows) {
        Some(last) => last.lines.extend(new.lines),
        None => blocks.push(new),
    }
}

/// How long the raw string is that begins `code`; 0: none does.
fn raw_string(code: &str) -> usize {
    let Some(rest) = code.trim_start_matches(['b', 'c']).strip_prefix('r') else {
        return 0;
    };
    let text = rest.trim_start_matches('#');
    let end = format!("\"{}", &rest[..rest.len() - text.len()]);
    let Some(text) = text.strip_prefix('"') else {
        return 0;
    };
    let after = text.find(&end).map_or("", |at| &text[at + end.len()..]);
    code.len() - after.len()
}

/// How long the string or character is that begins `code`; 0: none does, or it is a lifetime.
fn quoted(code: &str) -> usize {
    let mut chars = code.char_indices();
    match chars.next() {
        Some((_, '"')) => {
            while let Some((at, c)) = chars.next() {
                match c {
                    '\\' => drop(chars.next()),
                    '"' => return at + 1,
                    _ => {}
                }
            }
            code.len()
        }
        Some((_, '\'')) => match (chars.next(), chars.next()) {
            (Some((_, '\\')), Some((at, c))) => {
                let from = at + c.len_utf8();
                code[from..].find('\'').map_or(0, |end| from + end + 1)
            }
            (Some(_), Some((at, '\''))) => at + 1,
            _ => 0,
        },
        _ => 0,
    }
}

fn block_comment(code: &str) -> usize {
    let (mut depth, mut at) = (0, 0);
    loop {
        let rest = &code[at..];
        if rest.starts_with("/*") {
            (depth, at) = (depth + 1, at + 2);
        } else if rest.starts_with("*/") {
            (depth, at) = (depth - 1, at + 2);
        } else {
            at += rest.chars().next().map_or(0, char::len_utf8);
        }
        if depth == 0 || at == code.len() {
            return at;
        }
    }
}

fn comments_of_rust(text: &str) -> Vec<Block> {
    let mut blocks = vec![];
    let (mut at, mut line, mut in_word) = (0, 1, false);
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let marker = (["//!", "///", "//", "/*"].into_iter()).find(|m| rest.starts_with(m));
        let len = match marker {
            Some("/*") => block_comment(rest),
            Some(_) => rest.find('\n').unwrap_or(rest.len()),
            None if in_word => quoted(rest),
            None => raw_string(rest).max(quoted(rest)),
        };
        if let Some(marker) = marker {
            let before = text[..at].rsplit('\n').next().unwrap_or_default();
            let said = rest[marker.len()..len].split('\n');
            let new = Block {
                line,
                marker,
                alone: before.trim().is_empty(),
                lines: said.map(|l| l.trim().to_owned()).collect(),
            };
            add(&mut blocks, new);
        }
        in_word = len == 0 && (c.is_alphanumeric() || c == '_');
        let next = at + len.max(c.len_utf8());
        line += text[at..next].matches('\n').count();
        at = next;
    }
    blocks
}

fn comments_of_script(text: &str, marker: &'static str) -> Vec<Block> {
    let mut blocks = vec![];
    for (i, line) in text.lines().enumerate() {
        if let Some(said) = line.trim_start().strip_prefix(marker) {
            let new = Block {
                line: i + 1,
                marker,
                alone: true,
                lines: vec![said.trim().to_owned()],
            };
            add(&mut blocks, new);
        }
    }
    blocks
}

fn has_word(text: &str, word: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word).any(|(at, _)| {
        !text[..at].ends_with(is_part) && !text[at + word.len()..].starts_with(is_part)
    })
}

fn excuses(block: &Block) -> Vec<&'static str> {
    let said = block.lines.join(" ");
    let small = said.to_lowercase();
    let excuses = EXCUSES.into_iter().filter(|w| has_word(&small, w));
    let notes = NOTES.into_iter().filter(|w| has_word(&said, w));
    excuses.chain(notes).collect()
}

fn allows_dead_code(line: &str) -> bool {
    let line = line.trim_start();
    (line.starts_with("#[") || line.starts_with("#!["))
        && ["allow(", "expect("].iter().any(|a| line.contains(a))
        && ["dead_code", "unused"].iter().any(|l| has_word(line, l))
}

/// A line for each. `path`: from the top of the repository.
fn faults(path: &Path, text: &str) -> Vec<String> {
    let kind = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    let blocks = match kind {
        "rs" => comments_of_rust(text),
        "sql" => comments_of_script(text, "--"),
        "js" => comments_of_script(text, "//"),
        "py" | "sh" | "toml" => comments_of_script(text, "#"),
        _ => return vec![],
    };
    let at = |line: usize, what: String| format!("{}:{line}: {what}", path.display());
    let mut faults = vec![];
    for block in &blocks {
        let words = excuses(block).into_iter();
        faults.extend(words.map(|word| at(block.line, format!("the excuse \"{word}\""))));
        let most = match block.marker {
            _ if kind != "rs" => usize::MAX,
            "//!" => MAX_MODULE_DOC,
            _ if path.starts_with("crates/clerse-protocol") => usize::MAX,
            _ => MAX_BLOCK,
        };
        let lines = block.lines.len();
        if lines > most {
            faults.push(at(
                block.line,
                format!("a comment of {lines} lines, more than {most}"),
            ));
        }
    }
    let is_test = path
        .iter()
        .any(|part| part == "tests" || part == "tests.rs");
    if kind == "rs" && !is_test {
        let dead = (text.lines().enumerate()).filter(|(_, line)| allows_dead_code(line));
        faults.extend(dead.map(|(i, _)| at(i + 1, "dead code is allowed".into())));
    }
    faults
}

fn files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            found.push(path);
        } else if !path.ends_with("crates/vendor") && !path.ends_with("dev/fixtures") {
            files(&path, found);
        }
    }
}

#[test]
fn no_comment_excuses_the_code_or_runs_on() {
    let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let top = top.canonicalize().unwrap();
    let mut found = vec![];
    for dir in ["crates", "dev"] {
        files(&top.join(dir), &mut found);
    }
    found.sort();
    let mut bad = vec![];
    for path in found {
        if let Ok(text) = std::fs::read_to_string(&path) {
            bad.extend(faults(path.strip_prefix(&top).unwrap(), &text));
        }
    }
    assert!(bad.is_empty(), "{}\n\n{WHAT_TO_DO}", bad.join("\n"));
}

#[test]
fn each_fault_is_found() {
    let count = |path: &str, text: &str| faults(Path::new(path), text).len();
    let code = "crates/clerse-ui/src/a.rs";
    for bad in [
        "// Ponytail: one lock for all.\n",
        "let a = 1; // fine for ten rows\n",
        "/// It is good\n/// enough.\nfn a() {}\n",
        "/* It cannot happen. */\n",
        "// TODO\n",
        "#[allow(dead_code)]\nfn a() {}\n",
        "    #[expect(unused, clippy::all)]\n",
        "// 1\n// 2\n// 3\n// 4\n",
        "/*\n2\n3\n*/\n",
        &"//! a\n".repeat(9),
        "let a = '\"'; // for now\n",
        "let a = b'\"'; // for now\n",
        "let a = '\\''; // for now\n",
        "let a = r#\"\"\"#; // for now\n",
        "let a = \"\\\\\"; // for now\n",
        "fn a<'a>(b: &'a str) {} // for now\n",
    ] {
        assert_eq!(count(code, bad), 1, "{bad}");
    }
    for good in [
        "let a = \"for now // for now\";\n",
        "let a = r#\"// \"for now\"#;\n",
        "// A done, a running and a todo step; rarely more.\n",
        "// 1\n// 2\n// 3\n\n// 1\n// 2\n// 3\n/// 1\n/// 2\n/// 3\n",
        "let a = 1; // 1\nlet b = 2; // 2\nlet c = 3; // 3\nlet d = 4; // 4\n",
        &"//! a\n".repeat(8),
    ] {
        assert_eq!(count(code, good), 0, "{good}");
    }
    let long = "/// a\n".repeat(4);
    assert_eq!(count("crates/clerse-protocol/src/a.rs", &long), 0);
    let dead = "#[allow(dead_code)]\n";
    assert_eq!(count("crates/clerse-ui/src/a/tests.rs", dead), 0);
    assert_eq!(count("dev/a.sh", "# for now\n"), 1);
    assert_eq!(count("crates/a/1.sql", "  -- for now\n"), 1);
}
