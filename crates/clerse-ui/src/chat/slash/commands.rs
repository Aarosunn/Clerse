//! What can be typed after `/`: the commands an agent has, ours, which match, and what running one
//! means.

use super::*;

/// Commands that only work in Claude's terminal UI (the artifact's `SLASH_NA`). The CLI's own
/// `terminal_only` flags add to these; a name here is never a pass-through row even when the CLI
/// lists it as an ordinary command (it lists `config` and `mcp`, which need its TUI).
pub const TERMINAL_ONLY: [&str; 14] = [
    "login",
    "logout",
    "memory",
    "config",
    "doctor",
    "mcp",
    "permissions",
    "plan",
    "resume",
    "hooks",
    "ide",
    "terminal-setup",
    "vim",
    "exit",
];

/// Sent to Claude as typed, but never listed (owner: no cost page yet).
const UNLISTED: &str = "cost";

/// Listed right after `/clear` whether or not the chat has reported its commands yet.
const COMPACT: &str = "compact";

/// The note of a terminal-only row.
const NOT_HERE: &str = "not supported in Clerse";

/// A Clerse shortcut: typed in full or picked, it opens something in Clerse instead of reaching
/// Claude (`SLASH_NATIVE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Native {
    Clear,
    Model,
    Effort,
    Context,
    Usage,
}

impl Native {
    /// The shortcuts listed after the chat's own commands (`/clear` is listed first).
    const AFTER: [Native; 4] = [
        Native::Model,
        Native::Effort,
        Native::Context,
        Native::Usage,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Native::Clear => "clear",
            Native::Model => "model",
            Native::Effort => "effort",
            Native::Context => "context",
            Native::Usage => "usage",
        }
    }

    /// What it opens, the row's note.
    pub fn note(self) -> &'static str {
        match self {
            Native::Clear => "clears this chat, fresh session",
            Native::Model => "opens the model picker",
            Native::Effort => "opens the effort picker",
            Native::Context => "opens context",
            Native::Usage => "opens Settings › Usage",
        }
    }

    pub fn from_name(name: &str) -> Option<Native> {
        [Native::Clear]
            .into_iter()
            .chain(Native::AFTER)
            .find(|n| n.name() == name)
    }
}

/// What a row is, which decides what picking it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Native(Native),
    /// Sent to Claude: picking fills `/<name> ` for the user to finish and send.
    Pass,
    /// Only works in the terminal: drawn dimmed; picking it shows why, nothing is sent.
    TerminalOnly,
    /// Not with the chat's CLI: never listed. Typed, with words after it too, it shows why, nothing
    /// is sent.
    Missing(Driver),
    /// A workspace file (`@` list): picking it writes `@<path> `.
    File,
}

/// One row of the `/` list, before filtering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Without the leading `/`.
    pub name: String,
    pub note: String,
    pub kind: RowKind,
}

/// The `/` list for a chat whose CLI reported `commands` (empty before any process ran), in the
/// owner's order; each name once. `who` is what the user calls the agent the chat runs on, by
/// `driver`.
pub fn slash_rows(commands: &[SlashCommand], driver: Driver, who: &str) -> Vec<Row> {
    let terminal = |c: &SlashCommand| c.terminal_only || TERMINAL_ONLY.contains(&c.name.as_str());
    let native = |n: Native| Row {
        name: n.name().into(),
        note: n.note().into(),
        kind: RowKind::Native(n),
    };
    let pass = |name: &str, description: Option<&String>| Row {
        name: name.into(),
        note: (description.cloned()).unwrap_or_else(|| format!("sent to {who}")),
        kind: RowKind::Pass,
    };
    let compact = match driver {
        // The daemon refuses it (ADR 0035).
        Driver::Antigravity => Row {
            name: COMPACT.into(),
            note: String::new(),
            kind: RowKind::Missing(driver),
        },
        Driver::Claude | Driver::Codex | Driver::Unknown => {
            let own = commands.iter().find(|c| c.name == COMPACT);
            pass(COMPACT, own.and_then(|c| c.description.as_ref()))
        }
    };
    let mut rows = vec![native(Native::Clear), compact];
    let own = commands.iter().filter(|c| {
        Native::from_name(&c.name).is_none()
            && c.name != COMPACT
            && c.name != UNLISTED
            && !terminal(c)
    });
    rows.extend(own.map(|c| pass(&c.name, c.description.as_ref())));
    rows.extend(Native::AFTER.map(native));
    let reported = commands
        .iter()
        .filter(|c| c.terminal_only && Native::from_name(&c.name).is_none())
        .map(|c| c.name.as_str());
    let known = match driver {
        Driver::Claude => &TERMINAL_ONLY[..],
        Driver::Codex | Driver::Antigravity | Driver::Unknown => &[],
    };
    for name in reported.chain(known.iter().copied()) {
        if name != UNLISTED && !rows.iter().any(|r| r.name == name) {
            rows.push(Row {
                name: name.into(),
                note: NOT_HERE.into(),
                kind: RowKind::TerminalOnly,
            });
        }
    }
    rows
}

/// Which list is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `/word` at the start of the text: commands.
    Slash,
    /// `@word` after whitespace: workspace files.
    File,
}

/// What the list completes (`sugQuery`): the leading `/word`, or the `@word`, just before the
/// caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub kind: Kind,
    /// Byte offset where the completed text starts (the `/` or `@`).
    pub from: usize,
    /// The typed letters after it.
    pub q: String,
}

/// The letters a command name is made of (the artifact's `[\w:-]`; JS `\w` is ASCII).
fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-')
}

/// The query at `caret` in `text`: the whole text before the caret is `/` and name letters, or
/// it ends in an `@word` (`mention::query`).
pub fn query(text: &str, caret: usize) -> Option<Query> {
    let before = text.get(..caret)?;
    if let Some(q) = before.strip_prefix('/')
        && q.chars().all(name_char)
    {
        return Some(Query {
            kind: Kind::Slash,
            from: 0,
            q: q.into(),
        });
    }
    let (from, q) = mention::query(text, caret)?;
    Some(Query {
        kind: Kind::File,
        from,
        q: q.into(),
    })
}

/// A row that matches the query, as drawn: its label (`/name`) and the part of it that matched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub row: Row,
    pub label: String,
    /// Byte range of `label` that matched the query (empty for an empty query).
    pub matched: Range<usize>,
}

/// The rows matching `q`, ranked like `sugUpdate`: names starting with it first, then names
/// containing it, each group in list order (a stable sort). Case-insensitive.
pub fn rank(rows: &[Row], q: &str) -> Vec<Shown> {
    let lq = q.to_ascii_lowercase();
    let mut hits: Vec<(usize, Shown)> = rows
        .iter()
        .filter(|r| !matches!(r.kind, RowKind::Missing(_)))
        .filter_map(|r| {
            let at = r.name.to_ascii_lowercase().find(&lq)?;
            let tier = usize::from(at != 0);
            // The label's `/` comes first; an empty query lights nothing.
            let matched = if lq.is_empty() {
                0..0
            } else {
                1 + at..1 + at + lq.len()
            };
            let label = format!("/{}", r.name);
            Some((
                tier,
                Shown {
                    row: r.clone(),
                    label,
                    matched,
                },
            ))
        })
        .collect();
    hits.sort_by_key(|(tier, _)| *tier);
    hits.into_iter().map(|(_, s)| s).collect()
}

/// The message a terminal-only command shows in the list box.
pub fn not_supported(name: &str) -> String {
    format!("/{name} is not supported in Clerse (it only works in the terminal)")
}

/// The message of a command that the chat's CLI does not have here.
fn missing(name: &str, driver: Driver) -> String {
    format!("/{name} is not available with {}", agent_name(driver))
}

/// What the list box says for `/clear` on an empty project's "New chat": the chat (its window and
/// session) starts with its first message.
pub const SEND_FIRST: &str = "send a message first: the chat starts with it";

/// What the list box says when the daemon refused `/clear` because a turn is running.
pub const CLEAR_BUSY: &str = "a turn is running: stop it first, then /clear";

/// What Enter on a whole `/command` does (`slashRun`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    /// A Clerse shortcut: run it here, nothing is sent.
    Native(Native),
    /// A command that does not work here: this message shows, nothing is sent.
    Explain(String),
    /// Anything else (a pass-through, an unknown command, plain text): sent to Claude as typed.
    Send,
}

/// Enter on `text` (`slashRun`): only a lone `/name` (surrounding spaces ignored) is ever kept
/// from the CLI, and one it does not have, whatever follows.
pub fn run(text: &str, rows: &[Row]) -> Run {
    let Some(name) = text.trim().strip_prefix('/') else {
        return Run::Send;
    };
    let first = name.split_whitespace().next().unwrap_or_default();
    if let Some(RowKind::Missing(driver)) = rows.iter().find(|r| r.name == first).map(|r| r.kind) {
        return Run::Explain(missing(first, driver));
    }
    if name.is_empty() || !name.chars().all(name_char) {
        return Run::Send;
    }
    match rows.iter().find(|r| r.name == name).map(|r| r.kind) {
        Some(RowKind::Native(n)) => Run::Native(n),
        Some(RowKind::TerminalOnly) => Run::Explain(not_supported(name)),
        _ => Run::Send,
    }
}
