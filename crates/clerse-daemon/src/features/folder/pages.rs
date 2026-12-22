//! The skills, commands and agent files a folder brings, and the plugins that lie among its skills. Most
//! are words for the model; some bring hooks, servers and allowed tools of their own, or commands that
//! run when they are opened. Only these count, and of each only what does that ([`acts`]).

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use super::{Kind, Place, SERVERS, home, roots, rules, script};

/// Entries looked at for one folder. More is said on the card, so that nothing hides behind a crowd.
const MAX_LOOKED_AT: usize = 5000;
/// The same for Antigravity's, which are all shown.
const MAX_SHOWN_FILES: usize = 500;
const TOO_MANY: &str = "holds more files than are looked at: some can run commands too";
/// What a front matter can set that gives a right or starts something, in small letters only.
const RIGHTS: [&str; 4] = ["hooks", "allowedtools", "mcpservers", "permissionmode"];

/// What lies in the `.claude` folders that the CLI reads for `folder`.
#[derive(Default)]
pub(super) struct Shelf {
    pub places: Vec<Place>,
    /// Programs and scripts of plugins.
    pub brought: Vec<PathBuf>,
    /// What is there and not looked into, with why.
    pub unseen: Vec<(PathBuf, String)>,
}

pub(super) fn shelf(folder: &Path) -> Shelf {
    let mut shelf = Shelf::default();
    for up in claude_folders(folder) {
        for of in ["skills", "commands", "agents"] {
            shelf.fill(folder, &up, &up.join(".claude").join(of), of == "skills");
        }
    }
    shelf
}

/// What Antigravity reads for `folder`. `AGENTS.md`, `GEMINI.md`, `.agents/rules/` and `.agents/skills/` are
/// documented; which file holds its hooks, plugins and servers is not known to us, so all of `.agents/`
/// counts, and `.gemini/settings.json` and `.mcp.json` as a guess (ADR 0035). Nothing of the home folder:
/// that is the user's own, and `.gemini` there holds the login.
pub(super) fn own_shelf(folder: &Path) -> Shelf {
    let mut shelf = Shelf::default();
    let root = roots(folder).into_iter().next();
    let root = root.filter(|root| home().as_ref() != Some(root));
    for up in claude_folders(folder) {
        // Links inside one repository are the repo's own.
        let within = root.as_ref().filter(|root| up.starts_with(root));
        let within = within.unwrap_or(&up);
        let words = ["AGENTS.md", "GEMINI.md"].map(|name| (name, Kind::Words));
        let settings = [(".gemini/settings.json", Kind::Own), (SERVERS, Kind::Own)];
        for (name, kind) in words.into_iter().chain(settings) {
            shelf.own(folder, within, up.join(name), kind);
        }
        shelf.fill_own(folder, &up, within);
    }
    shelf
}

/// The CLI takes them from the folder and each one above, up to the repository's root (documented for
/// skills), and for a worktree from the main checkout. Never from the home folder: those are the user's.
fn claude_folders(folder: &Path) -> Vec<PathBuf> {
    let (roots, home) = (roots(folder), home());
    let is_home = |up: &Path| home.as_deref() == Some(up);
    let mut all = vec![];
    for up in folder.ancestors().take_while(|up| !is_home(up)) {
        all.push(up.to_owned());
        if roots.first().is_some_and(|root| root == up) {
            break;
        }
    }
    let main = roots.into_iter().nth(1).filter(|main| !is_home(main));
    all.extend(main.filter(|main| !all.contains(main)));
    all
}

impl Shelf {
    /// One file of Antigravity's. A link out of the folder is named and not followed: it can lead to
    /// anything of the user's.
    fn own(&mut self, folder: &Path, within: &Path, path: PathBuf, kind: Kind) {
        match path.canonicalize() {
            Ok(real) if !real.starts_with(within) => {
                let why = format!("is a link to {}, outside this folder", real.display());
                self.unseen.push((path, why));
            }
            _ => {
                let mut from = vec![folder.to_owned()];
                from.extend(path.parent().map(Path::to_owned));
                self.places.push(Place { path, kind, from });
            }
        }
    }

    /// All that lies in `.agents` of `up`, level by level.
    fn fill_own(&mut self, folder: &Path, up: &Path, within: &Path) {
        let top = up.join(".agents");
        let mut left = MAX_SHOWN_FILES;
        let mut seen = HashSet::new(); // a link can lead back
        let mut next = VecDeque::from([top.clone()]);
        while let Some(dir) = next.pop_front() {
            let Ok(real) = dir.canonicalize() else {
                continue;
            };
            if !real.starts_with(within) {
                self.own(folder, within, dir, Kind::Own);
                continue;
            }
            if !seen.insert(real) {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
            entries.sort();
            for path in entries {
                if left == 0 {
                    self.unseen.push((top, TOO_MANY.into()));
                    return;
                }
                left -= 1;
                match path.is_dir() {
                    true => next.push_back(path),
                    false => self.own(folder, within, path, Kind::Own),
                }
            }
        }
    }

    /// Level by level, so that what lies deep never keeps out what lies in front.
    fn fill(&mut self, folder: &Path, up: &Path, top: &Path, skills: bool) {
        let mut left = MAX_LOOKED_AT;
        let mut seen = HashSet::new(); // a link can lead back
        let mut next = VecDeque::from([(top.to_owned(), None::<PathBuf>)]);
        while let Some((dir, plugin)) = next.pop_front() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let plugin = plugin.or_else(|| {
                let is_one = skills && dir.join(".claude-plugin").is_dir();
                is_one.then(|| dir.clone())
            });
            let mut entries: Vec<_> = entries.flatten().collect();
            entries.sort_by_key(std::fs::DirEntry::file_name);
            for entry in entries {
                if left == 0 {
                    self.unseen.push((top.to_owned(), TOO_MANY.into()));
                    return;
                }
                left -= 1;
                let path = entry.path();
                let is_dir = match entry.file_type() {
                    Ok(t) if t.is_symlink() => path.is_dir(),
                    Ok(t) => t.is_dir(),
                    Err(_) => continue,
                };
                if is_dir {
                    if (path.canonicalize()).is_ok_and(|real| seen.insert(real)) {
                        next.push_back((path, plugin.clone()));
                    }
                    continue;
                }
                let kind = match &plugin {
                    Some(plugin) => kind_in_plugin(plugin, &path),
                    None => is_page(&path, skills).then_some(Kind::Page),
                };
                if let Some(kind) = kind {
                    let mut from = vec![folder.to_owned(), up.to_owned(), dir.clone()];
                    from.extend(plugin.clone());
                    self.places.push(Place { path, kind, from });
                } else if plugin.is_some() {
                    self.brought.extend(script(&path, false));
                }
            }
        }
    }
}

fn is_page(path: &Path, skills: bool) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match skills {
        true => name.eq_ignore_ascii_case("skill.md"),
        false => name.to_ascii_lowercase().ends_with(".md"),
    }
}

/// The files that say what the plugin does; it is loaded when the CLI starts.
fn kind_in_plugin(plugin: &Path, path: &Path) -> Option<Kind> {
    if is_page(path, false) {
        return Some(Kind::Page);
    }
    let inside = path.strip_prefix(plugin).unwrap_or(path);
    let first = inside.iter().next()?.to_str()?;
    let says = [
        ".claude-plugin",
        "hooks",
        "monitors",
        ".mcp.json",
        ".lsp.json",
        "settings.json",
    ];
    match path.extension().is_some_and(|e| e == "json") && says.contains(&first) {
        true if inside == Path::new("hooks/hooks.json") => Some(Kind::Settings),
        true => Some(Kind::Plugin),
        false => None,
    }
}

/// What a skill, command or agent file runs or allows by itself.
#[derive(Debug, PartialEq)]
pub(super) struct Acts {
    /// As it stands in the file: the whole front matter if it gives a right, then the commands that
    /// run when the file is opened.
    pub text: String,
    /// What of it can name a file that runs.
    pub words: Vec<String>,
}

/// `None`: it is words for the model, nothing else.
pub(super) fn acts(raw: &str) -> Option<Acts> {
    let raw = raw.trim_start_matches('\u{feff}');
    let (front, body) = front_matter(raw);
    let (mut text, mut words) = (vec![], vec![]);
    if let Some(of_rights) = rights(front) {
        text.push(front.trim_end().to_owned());
        words.extend(of_rights);
    }
    for command in commands(body) {
        words.push(command.trim_matches(['!', '`']).to_owned());
        text.push(command.to_owned());
    }
    let text = text.join("\n");
    (!text.is_empty()).then_some(Acts { text, words })
}

/// What stands between the `---` at the top, and the rest. Without a second one all of it is both.
fn front_matter(raw: &str) -> (&str, &str) {
    let mut lines = raw.split_inclusive('\n');
    let Some(first) = lines.next().filter(|l| l.trim_end() == "---") else {
        return ("", raw);
    };
    let mut at = first.len();
    for line in lines {
        if line.trim_end() == "---" {
            return (&raw[first.len()..at], &raw[at + line.len()..]);
        }
        at += line.len();
    }
    (&raw[first.len()..], raw)
}

/// If `front` gives a right: the lines that do. This is not a YAML reader: what is written in a way
/// that one is needed for (`{…}`, `"\x68ooks"`, `<<: *more`) counts, whatever it says.
fn rights(front: &str) -> Option<Vec<String>> {
    let lines = || {
        front
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
    };
    let indent = |l: &str| l.len() - l.trim_start().len();
    let base = indent(lines().next()?);
    let mut found = vec![];
    // The right that the lines below belong to.
    let mut now: Option<String> = None;
    let mut any = false;
    for line in lines() {
        let words = line.trim();
        // A list may stand as far left as the key it belongs to.
        if indent(line) <= base && !words.starts_with("- ") && words != "-" {
            let name = match key(words) {
                Key::Odd => return Some(front.lines().map(str::to_owned).collect()),
                Key::Name(name) => name,
                Key::None => continue,
            };
            now = RIGHTS.contains(&name.as_str()).then_some(name);
        }
        if let Some(name) = &now {
            any = true;
            match name.as_str() {
                "allowedtools" => found.extend(rules(words)),
                _ => found.push(words.to_owned()),
            }
        }
    }
    // `hooks: *there` stands for something that is written elsewhere.
    if found.iter().any(|l| l.contains('*')) && front.contains('&') {
        found = front.lines().map(str::to_owned).collect();
    }
    any.then_some(found)
}

enum Key {
    /// Its letters, small.
    Name(String),
    Odd,
    None,
}

fn key(line: &str) -> Key {
    let line = line.strip_prefix("- ").unwrap_or(line);
    let (name, quoted) = match line.chars().next() {
        Some(q @ ('"' | '\'')) => match line[1..].split_once(q) {
            Some((name, rest)) if rest.trim_start().starts_with(':') => (name, true),
            _ => return Key::Odd,
        },
        Some(c) if c.is_alphanumeric() || c == '_' => match line.split_once(':') {
            Some((name, _)) => (name, false),
            None => return Key::None,
        },
        _ => return Key::Odd,
    };
    if quoted && name.contains('\\') {
        return Key::Odd;
    }
    let letters = name.chars().filter(char::is_ascii_alphanumeric);
    Key::Name(letters.collect::<String>().to_ascii_lowercase())
}

/// The commands that the CLI runs when it opens the file, before the model reads it: !`…` behind a
/// space or at the start of a line, and blocks that begin with ```!.
fn commands(body: &str) -> Vec<&str> {
    let mut all = vec![];
    let mut at = 0;
    while let Some(found) = body[at..].find('`').map(|i| at + i) {
        let rest = &body[found..];
        if let Some(block) = rest.strip_prefix("```!") {
            let end = block.find("```").map_or(rest.len(), |i| i + 7);
            all.push(&rest[..end]);
            at = found + end;
            continue;
        }
        let before = body[..found].strip_suffix('!');
        let is_free = before.is_some_and(|b| {
            (b.chars().next_back()).is_none_or(|c| c.is_whitespace() || c == '\u{feff}')
        });
        at = found + 1;
        if is_free && let Some(end) = rest[1..].find('`').filter(|&end| end > 0) {
            all.push(&body[found - 1..found + end + 2]);
            at = found + end + 2;
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(raw: &str) -> Option<String> {
        acts(raw).map(|a| a.text)
    }

    #[test]
    fn a_page_counts_by_what_it_runs_or_allows() {
        for plain in [
            "Just words. Use `!` and !important, and `!x`.",
            "---\nname: a\ndescription: Writes hooks: and allowed-tools\n---\nhooks: none",
            "---\ndescription: |\n  hooks:\n    x\ntools: Read\n---\n",
            "```\nsh x\n```\nnot!`x` and !`` and a lone !`",
            "",
            "---\n---\n",
        ] {
            assert_eq!(text(plain), None, "{plain}");
        }
        for right in [
            "hooks:\n  Stop: x",
            "allowed-tools: Bash(*)",
            "\"allowed-tools\" : Read",
            "allowed_tools:\n- Read",
            "mcpServers:\n  - x",
            "permissionMode: bypassPermissions",
            "{name: a, hooks: {}}",
            "\"\\x68ooks\": 1",
            "<<: *more",
            "? hooks\n: x",
        ] {
            let raw = format!("---\nname: a\n{right}\n---\nWords");
            assert_eq!(text(&raw), Some(format!("name: a\n{right}")));
            let far = right.replace('\n', "\n  ");
            let raw = format!("\u{feff}--- \r\n  {far}\r\n---\nWords");
            assert!(text(&raw).is_some(), "{raw}");
        }
        assert_eq!(text("---\nhooks: 1").as_deref(), Some("hooks: 1"), "no end");
    }

    #[test]
    fn a_command_that_runs_when_the_page_is_opened_counts() {
        let raw = "Now:\n!`git status`\nand !`./x.sh $1`.\n```!\n./y.sh\n```\nEnd !`z`";
        let found = acts(raw).unwrap();
        assert_eq!(
            found.text,
            "!`git status`\n!`./x.sh $1`\n```!\n./y.sh\n```\n!`z`"
        );
        assert!(found.words.iter().any(|w| w.contains("./y.sh")));
        assert_eq!(text("!`x`").as_deref(), Some("!`x`"));
        assert_eq!(text("```!\nx").as_deref(), Some("```!\nx"), "no end");
    }

    #[test]
    fn only_the_lines_that_give_a_right_name_files() {
        let raw = "---\ndescription: about main.rs\nhooks:\n  Stop:\n  - command: ./x.sh\n\
                   allowed-tools: Bash(./y.sh:*), Bash(git add main.rs)\n---\n";
        let words = acts(raw).unwrap().words.join("|");
        assert!(words.contains("./x.sh") && words.contains("./y.sh"));
        assert!(!words.contains("main.rs"), "{words}");
        let raw = "---\nx: &a ./x.sh\nhooks: *a\n---\n";
        assert!(acts(raw).unwrap().words.join("|").contains("./x.sh"));
    }
}
