//! What can be typed after `/`: the commands an agent has, ours, which match, and what running one
//! means.

use super::*;

/// Commands that need Claude's terminal UI, beside the CLI's own `terminal_slash_commands`: that
/// leaves out `config` and `mcp` (`dev/fixtures/claude/mode_auto.ndjson`).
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

const UNLISTED: &str = "cost";

const COMPACT: &str = "compact";

const NOT_HERE: &str = "not supported in Clerse";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Native {
    Clear,
    Model,
    Effort,
    Context,
    Usage,
}

impl Native {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Native(Native),
    Pass,
    TerminalOnly,
    /// Not with the chat's CLI: never listed, but typed it shows why.
    Missing(Driver),
    File,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub note: String,
    pub kind: RowKind,
}

/// `commands`: empty before any process ran. `who` is what the user calls the agent the chat runs
/// on.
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
        // ADR 0035.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Slash,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub kind: Kind,
    /// Byte offset of the `/` or `@`.
    pub from: usize,
    pub q: String,
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-')
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub row: Row,
    pub label: String,
    /// Byte range of `label`.
    pub matched: Range<usize>,
}

/// Names starting with `q` first, then names containing it, each group in list order.
pub fn rank(rows: &[Row], q: &str) -> Vec<Shown> {
    let lq = q.to_ascii_lowercase();
    let mut hits: Vec<(usize, Shown)> = rows
        .iter()
        .filter(|r| !matches!(r.kind, RowKind::Missing(_)))
        .filter_map(|r| {
            let at = r.name.to_ascii_lowercase().find(&lq)?;
            let tier = usize::from(at != 0);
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

pub fn not_supported(name: &str) -> String {
    format!("/{name} is not supported in Clerse (it only works in the terminal)")
}

fn missing(name: &str, driver: Driver) -> String {
    format!("/{name} is not available with {}", agent_name(driver))
}

pub const SEND_FIRST: &str = "send a message first: the chat starts with it";

pub const CLEAR_BUSY: &str = "a turn is running: stop it first, then /clear";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    Native(Native),
    Explain(String),
    Send,
}

/// Only a lone `/name` (surrounding spaces ignored) is ever kept from the CLI, and one it does not
/// have, whatever follows.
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
