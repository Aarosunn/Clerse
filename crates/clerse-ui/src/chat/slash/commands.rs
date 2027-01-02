use super::*;

pub static BEFORE_ANY_PROCESS: std::sync::LazyLock<Vec<SlashCommand>> =
    std::sync::LazyLock::new(|| {
        (clerse_protocol::CLAUDE_TERMINAL_ONLY.into_iter())
            .map(SlashCommand::terminal_only)
            .collect()
    });

const UNLISTED: &str = "cost";

const COMPACT: &str = "compact";

const NOT_HERE: &str = "not supported in Clerse";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Native {
    Clear,
    Wipe,
    WipeNow,
    Model,
    Effort,
    Context,
    Usage,
    Resume,
    Terminal,
    RemoteControl,
}

impl Native {
    const AFTER: [Native; 7] = [
        Native::Model,
        Native::Effort,
        Native::Context,
        Native::Usage,
        Native::Resume,
        Native::Terminal,
        Native::RemoteControl,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Native::Clear => "clear",
            Native::Wipe => "wipe",
            Native::WipeNow => "wipe-now",
            Native::Model => "model",
            Native::Effort => "effort",
            Native::Context => "context",
            Native::Usage => "usage",
            Native::Resume => "resume",
            Native::Terminal => "terminal",
            Native::RemoteControl => "remote-control",
        }
    }

    pub fn short(self) -> Option<&'static str> {
        (self == Native::RemoteControl).then_some("rc")
    }

    pub fn note(self) -> &'static str {
        match self {
            Native::Clear => "clears this chat, fresh session",
            Native::Wipe => "moves this chat to the trash, fresh session",
            Native::WipeNow => "erases this chat at once, no undo",
            Native::Model => "opens the model picker",
            Native::Effort => "opens the effort picker",
            Native::Context => "opens context",
            Native::Usage => "opens Settings › Usage",
            Native::Resume => "opens a Claude Code session",
            Native::Terminal => "copies a line that opens this chat in a terminal",
            Native::RemoteControl => "opens the phone link",
        }
    }

    pub fn from_name(name: &str) -> Option<Native> {
        [Native::Clear, Native::Wipe, Native::WipeNow]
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
    Missing(Driver),
    WithoutWords(Driver),
    File,
    Session(AccountId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub note: String,
    pub kind: RowKind,
}

impl Row {
    pub fn short(&self) -> Option<&'static str> {
        match self.kind {
            RowKind::Native(_) | RowKind::Missing(_) => Native::from_name(&self.name)?.short(),
            _ => None,
        }
    }
}

fn row_named<'a>(rows: &'a [Row], name: &str) -> Option<&'a Row> {
    (rows.iter().find(|r| r.name == name)).or_else(|| rows.iter().find(|r| r.short() == Some(name)))
}

pub fn slash_rows(commands: &[SlashCommand], driver: Driver, who: &str) -> Vec<Row> {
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
        Driver::Antigravity => Row {
            name: COMPACT.into(),
            note: String::new(),
            kind: RowKind::Missing(driver),
        },
        Driver::Claude | Driver::Codex | Driver::Unknown => {
            let own = commands.iter().find(|c| c.name == COMPACT);
            let kind = match driver {
                Driver::Codex => RowKind::WithoutWords(driver),
                _ => RowKind::Pass,
            };
            Row {
                kind,
                ..pass(COMPACT, own.and_then(|c| c.description.as_ref()))
            }
        }
    };
    let mut rows = vec![
        native(Native::Clear),
        native(Native::Wipe),
        native(Native::WipeNow),
        compact,
    ];
    let own = commands.iter().filter(|c| {
        Native::from_name(&c.name).is_none()
            && c.name != COMPACT
            && c.name != UNLISTED
            && !c.terminal_only
    });
    rows.extend(own.map(|c| pass(&c.name, c.description.as_ref())));
    rows.extend(Native::AFTER.map(|n| match (n, driver) {
        (Native::Terminal | Native::RemoteControl, Driver::Codex | Driver::Antigravity) => Row {
            kind: RowKind::Missing(driver),
            ..native(n)
        },
        _ => native(n),
    }));
    let reported = commands
        .iter()
        .filter(|c| c.terminal_only && Native::from_name(&c.name).is_none())
        .map(|c| c.name.as_str());
    for name in reported {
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
    Session,
    Chat,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub kind: Kind,
    pub from: usize,
    pub q: String,
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-')
}

pub fn is_command(text: &str) -> bool {
    let first = text.split_whitespace().next();
    let name = first.and_then(|word| word.strip_prefix('/'));
    name.is_some_and(|n| !n.is_empty() && n.chars().all(name_char))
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
    pub matched: Range<usize>,
    pub by_short: bool,
}

pub fn rank(rows: &[Row], q: &str) -> Vec<Shown> {
    let lq = q.to_ascii_lowercase();
    let mut hits: Vec<(usize, Shown)> = rows
        .iter()
        .filter(|r| !matches!(r.kind, RowKind::Missing(_)))
        .filter_map(|r| {
            if r.short() == Some(&lq) {
                let named = Shown {
                    row: r.clone(),
                    label: format!("/{}", r.name),
                    matched: 0..0,
                    by_short: true,
                };
                return Some((0, named));
            }
            let at = r.name.to_ascii_lowercase().find(&lq)?;
            if at > 0 && r.kind == RowKind::Native(Native::WipeNow) {
                return None;
            }
            let tier = match at {
                0 if r.name.len() == lq.len() => 0,
                0 => 1,
                _ => 2,
            };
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
                    by_short: false,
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

fn without_words(name: &str, driver: Driver) -> String {
    format!(
        "{} takes /{name} only without words behind it",
        agent_name(driver)
    )
}

pub const SEND_FIRST: &str = "send a message first: the chat starts with it";

pub const COPIED: &str = "Copied. Paste it into a terminal.";

pub const CLEAR: &str = "/clear";

pub const WIPE: &str = "/wipe";

pub const WIPE_NOW: &str = "/wipe-now";

pub(super) const WIPE_NOW_TAKES_NO_WORDS: &str =
    "/wipe-now erases only the chat it is typed in: send it without words behind it";

pub const CLEAR_BUSY: &str = "a turn is running: stop it first, then /clear";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    Native(Native),
    Explain(String),
    Send,
}

pub fn run(text: &str, rows: &[Row]) -> Run {
    let Some(name) = text.trim().strip_prefix('/') else {
        return Run::Send;
    };
    let first = name.split_whitespace().next().unwrap_or_default();
    let row = row_named(rows, first);
    let of_the_cli = row.is_none_or(|r| Native::from_name(&r.name).is_none());
    match row.map(|r| r.kind) {
        Some(RowKind::Missing(driver)) if name == first || of_the_cli => {
            return Run::Explain(missing(first, driver));
        }
        Some(RowKind::WithoutWords(driver)) if name != first => {
            return Run::Explain(without_words(first, driver));
        }
        Some(RowKind::Native(Native::WipeNow)) if name != first => {
            return Run::Explain(WIPE_NOW_TAKES_NO_WORDS.into());
        }
        _ => {}
    }
    if name.is_empty() || !name.chars().all(name_char) {
        return Run::Send;
    }
    match row_named(rows, name).map(|r| r.kind) {
        Some(RowKind::Native(n)) => Run::Native(n),
        Some(RowKind::TerminalOnly) => Run::Explain(not_supported(name)),
        _ => Run::Send,
    }
}
