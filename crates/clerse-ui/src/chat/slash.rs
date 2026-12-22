//! The composer's suggestion list: the `/` menu and, in the same box, the `@file` list (artifact `index.html` 2629-2700: `SLASH_NATIVE`, `SLASH_PASS`,
//! `SLASH_NA`, `SLASH_ROWS`, `sugQuery`, `sugUpdate`, `slashRun`, `sugPick` and the keydown that
//! owns the keys while the list is open). Pure: the workbench feeds it the input's text and caret
//! and the chat's commands (`chat.commands`) or the daemon's file answers (`project.files`), and
//! does what it answers; the composer draws it. The pure `@` query is in `mention.rs`.
//!
//! Owner's order (2026-12-05): `/clear`, `/compact`, the chat's skills and custom commands, the
//! Clerse shortcuts (`/model`, `/effort`, `/plan`, `/context`, `/usage`), then terminal-only
//! commands last, dimmed (Claude's; another CLI has none). A command the chat's CLI is known not to
//! have here is not listed, and typed it says so ([`RowKind::Missing`]). Unknown `/...` text is sent as typed; `/cost` is never listed
//! (it is sent as typed too).

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use super::mention;
use crate::derive::agent_name;
use clerse_protocol::{Driver, SlashCommand};
use clerse_theme::components::{SuggestRow, suggest_geom, suggest_scroll};
use clerse_theme::tokens::{SUGGEST_MAX_ROWS, SUGGEST_ROW_H};
use gpui::{Bounds, SharedString};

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

/// What the workbench does after a key or a pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The list took the key (moved, closed, or now shows a message); nothing else to do.
    Handled,
    /// Replace the input's text with `text`, the caret at `caret` (a picked pass-through).
    Fill { text: String, caret: usize },
    /// Clear the input and run this shortcut.
    Native(Native),
}

/// Cached filter output for one `/` query string against a fixed revision of base rows.
#[derive(Clone, Debug, PartialEq)]
struct CachedQuery {
    shown: Arc<[Shown]>,
    suggest: Arc<[SuggestRow]>,
}

/// Cap on cached `/` queries per command-list revision.
const QUERY_CACHE_CAP: usize = 64;

/// The `/` list's state for the composer that has the keys.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlashMenu {
    /// Open on this kind (`sug.kind`); `None` when shut or when it shows a message.
    kind: Option<Kind>,
    /// The `@word` the file list follows, from the first look at it until the list shuts. The
    /// daemon's answers are kept only while they are for these letters.
    files: Option<Query>,
    /// `project.files` has been sent for `files`.
    asked: bool,
    /// The rows matching what is typed (open only).
    pub shown: Arc<[Shown]>,
    /// Pre-built theme rows matching `shown`, returned by [`Self::view`] in O(1).
    suggest_rows: Arc<[SuggestRow]>,
    /// Per-query filter cache for `Kind::Slash`, valid for `cache_rev`.
    query_cache: HashMap<String, CachedQuery>,
    /// Revision of the base `Row` list that `query_cache` was built from.
    cache_rev: Option<u64>,
    /// The lit row.
    pub cursor: usize,
    /// A terminal-only command's message, shown in the list box until the text changes or the
    /// input loses the keys.
    pub message: Option<String>,
    /// Text and caret last seen, so a repaint of the input re-filters nothing.
    seen: Option<(String, usize)>,
    /// Counts openings: keys the list's rise, so it plays once per opening.
    pub opened: u64,
    /// How far the rows are scrolled (design px): the lit row stays whole in view.
    pub scroll: f32,
    /// Bumped whenever visible state (`kind`, `shown`, `cursor`, `scroll`, `message`, `opened`)
    /// changes, so callers can detect changes in O(1) without cloning `SlashMenu`.
    version: u64,
}

/// What the composer draws for the list.
#[derive(Clone, Debug, PartialEq)]
pub enum SuggestBody {
    Rows {
        rows: Arc<[SuggestRow]>,
        cursor: usize,
        scroll: f32,
    },
    Message(SharedString),
}

/// The list as the composer draws it; `opened` keys its rise.
#[derive(Clone, Debug, PartialEq)]
pub struct SuggestView {
    pub body: SuggestBody,
    pub opened: u64,
}

impl SlashMenu {
    /// The list of rows is open (it owns arrows, Enter, Tab and Esc).
    pub fn is_open(&self) -> bool {
        self.kind.is_some()
    }

    /// Something is drawn: the rows or a message.
    pub fn shows(&self) -> bool {
        self.is_open() || self.message.is_some()
    }

    /// Monotonic counter of visible state changes.
    pub fn version(&self) -> u64 {
        self.version
    }

    fn bump(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    /// The input's text or caret may have changed (`sugUpdate`): re-filter, or close when the
    /// caret is not in a `/word` or nothing matches. The lit row stays where it was (clamped)
    /// while the same kind of list stays open. A changed text drops a message.
    pub fn update(&mut self, text: &str, caret: usize, rows: &[Row]) {
        self.update_inner(text, caret, rows, None);
    }

    /// Like [`Self::update`], reusing cached filter results for `rows_rev` (invalidated whenever
    /// `rows_rev` changes).
    pub fn update_cached(&mut self, text: &str, caret: usize, rows: &[Row], rows_rev: u64) {
        self.update_inner(text, caret, rows, Some(rows_rev));
    }

    fn update_inner(&mut self, text: &str, caret: usize, rows: &[Row], rows_rev: Option<u64>) {
        let now = (text.to_string(), caret);
        if self.seen.as_ref() == Some(&now) {
            return;
        }
        self.seen = Some(now);
        let showed = self.shows();
        if self.message.take().is_some() {
            self.bump();
        }
        let Some(q) = query(text, caret) else {
            self.shut();
            return;
        };
        if q.kind == Kind::File {
            return self.follow_files(q);
        }
        self.files = None;
        let (shown, suggest) = self.rank_cached(rows, &q.q, rows_rev);
        if shown.is_empty() {
            if self.kind.take().is_some() {
                self.bump();
            }
            return;
        }
        self.cursor = if self.kind == Some(q.kind) {
            self.cursor.min(shown.len() - 1)
        } else {
            0
        };
        self.kind = Some(q.kind);
        self.shown = shown;
        self.suggest_rows = suggest;
        if !showed {
            self.opened += 1;
            self.scroll = 0.;
        }
        self.follow();
        self.bump();
    }

    fn rank_cached(
        &mut self,
        rows: &[Row],
        q: &str,
        rows_rev: Option<u64>,
    ) -> (Arc<[Shown]>, Arc<[SuggestRow]>) {
        if let Some(rev) = rows_rev {
            if self.cache_rev != Some(rev) {
                self.query_cache.clear();
                self.cache_rev = Some(rev);
            }
            if let Some(hit) = self.query_cache.get(q) {
                return (hit.shown.clone(), hit.suggest.clone());
            }
            let shown: Arc<[Shown]> = rank(rows, q).into();
            let suggest: Arc<[SuggestRow]> = shown.iter().map(suggest_row).collect();
            if self.query_cache.len() >= QUERY_CACHE_CAP {
                self.query_cache.clear();
            }
            self.query_cache.insert(
                q.to_owned(),
                CachedQuery {
                    shown: shown.clone(),
                    suggest: suggest.clone(),
                },
            );
            (shown, suggest)
        } else {
            let shown: Arc<[Shown]> = rank(rows, q).into();
            let suggest: Arc<[SuggestRow]> = shown.iter().map(suggest_row).collect();
            (shown, suggest)
        }
    }

    /// The caret is in an `@word` (`q`): when it is a new one, the answer for it is wanted
    /// (`wants_files`). What the list shows stays until that answer comes; before any, nothing.
    fn follow_files(&mut self, q: Query) {
        if self.kind != Some(Kind::File) {
            if self.kind.take().is_some() {
                self.bump();
            }
            self.shown = Arc::from([]);
            self.suggest_rows = Arc::from([]);
        }
        if self.files.as_ref() != Some(&q) {
            self.files = Some(q);
            self.asked = false;
        }
    }

    /// The letters of the `@word` whose files have not been asked for yet.
    pub fn wants_files(&self) -> Option<&str> {
        self.files
            .as_ref()
            .filter(|_| !self.asked)
            .map(|q| q.q.as_str())
    }

    /// The moment to ask for `q`'s files came (the typing paused): `true` once, and only if the
    /// caret is still in that `@word`.
    pub fn take_ask(&mut self, q: &str) -> bool {
        let due = self.wants_files() == Some(q);
        self.asked |= due;
        due
    }

    /// The daemon's files for `q`, in its order. An answer for letters that are no longer the
    /// `@word` (typing went on, the list was shut) is dropped. An empty one shuts the list; the
    /// lit row stays where it was (clamped) while the list stays open.
    pub fn offer_files(&mut self, q: &str, files: Vec<String>) {
        if self.files.as_ref().is_none_or(|f| f.q != q) {
            return;
        }
        let showed = self.shows();
        let shown: Arc<[Shown]> = files.into_iter().map(|p| file_row(p, q)).collect();
        if shown.is_empty() {
            self.shown = shown;
            self.suggest_rows = Arc::from([]);
            if self.kind.take().is_some() {
                self.bump();
            }
            return;
        }
        self.cursor = if self.kind == Some(Kind::File) {
            self.cursor.min(shown.len() - 1)
        } else {
            0
        };
        self.kind = Some(Kind::File);
        self.suggest_rows = shown.iter().map(suggest_row).collect();
        self.shown = shown;
        if !showed {
            self.opened += 1;
            self.scroll = 0.;
        }
        self.follow();
        self.bump();
    }

    /// What the composer draws, if anything.
    pub fn view(&self) -> Option<SuggestView> {
        let body = if let Some(m) = &self.message {
            SuggestBody::Message(m.clone().into())
        } else if self.is_open() {
            SuggestBody::Rows {
                rows: self.suggest_rows.clone(),
                cursor: self.cursor,
                scroll: self.scroll,
            }
        } else {
            return None;
        };
        Some(SuggestView {
            body,
            opened: self.opened,
        })
    }

    /// Scroll as little as keeps the lit row whole (the viewport's height depends only on how
    /// many rows there are, not on the composer's width).
    fn follow(&mut self) {
        let zero = Bounds::default();
        let g = suggest_geom(zero, 0., self.shown.len(), SUGGEST_ROW_H, SUGGEST_MAX_ROWS);
        self.scroll = suggest_scroll(self.cursor, self.scroll, &g);
    }

    /// Which list is open.
    pub fn kind(&self) -> Option<Kind> {
        self.kind
    }

    /// The rows changed (the chat's commands arrived): an open `/` list re-filters the same text.
    pub fn refresh(&mut self, rows: &[Row]) {
        self.query_cache.clear();
        self.cache_rev = None;
        if self.kind == Some(Kind::Slash)
            && let Some((text, caret)) = self.seen.take()
        {
            self.update(&text, caret, rows);
        }
    }

    /// Re-filter an open `/` list only when `rows_rev` differs from the revision already cached.
    /// Returns `true` if a refresh ran.
    pub fn refresh_cached(&mut self, rows: &[Row], rows_rev: u64) -> bool {
        if self.cache_rev == Some(rows_rev) {
            return false;
        }
        self.query_cache.clear();
        self.cache_rev = Some(rows_rev);
        if self.kind == Some(Kind::Slash)
            && let Some((text, caret)) = self.seen.take()
        {
            self.update_cached(&text, caret, rows, rows_rev);
            return true;
        }
        false
    }

    /// Esc: shut the list. It stays shut until the text changes.
    pub fn close(&mut self) {
        self.shut();
        if self.message.take().is_some() {
            self.bump();
        }
    }

    /// Nothing open and no `@word` followed: an answer still on its way has no list to open.
    fn shut(&mut self) {
        if self.kind.take().is_some() {
            self.bump();
        }
        self.files = None;
    }

    /// The input lost the keys: shut, and the next look at the text decides afresh.
    pub fn blur(&mut self) {
        self.close();
        self.seen = None;
    }

    /// A key while the input has the focus. `None`: not the list's key, the input handles it.
    pub fn key(&mut self, key: &str, text: &str, rows: &[Row]) -> Option<Outcome> {
        if !self.is_open() {
            // Enter on a whole `/command` with the list shut (`slashRun`).
            return (key == "enter").then(|| self.run(text, rows)).flatten();
        }
        let n = self.shown.len();
        match key {
            "down" => self.cursor = (self.cursor + 1) % n,
            "up" => self.cursor = (self.cursor + n - 1) % n,
            "enter" | "tab" => return Some(self.pick(self.cursor, text, rows)),
            "escape" => self.close(),
            _ => return None,
        }
        self.follow();
        self.bump();
        Some(Outcome::Handled)
    }

    /// Row `i` was picked (Enter, Tab or a click) with `text` in the input (`sugPick`). A file
    /// replaces the `@word` with `@<path> `. A pass-through fills `/<name> ` before what followed
    /// the caret. The caret goes after what was written.
    pub fn pick(&mut self, i: usize, text: &str, rows: &[Row]) -> Outcome {
        let Some(s) = self.shown.get(i).filter(|_| self.is_open()) else {
            return Outcome::Handled;
        };
        let label = s.label.clone();
        let caret = self.seen.as_ref().map_or(text.len(), |(_, c)| *c);
        let rest = text.get(caret..).unwrap_or("");
        if let (Some(Kind::File), Some(at)) = (self.kind, self.files.as_ref().map(|f| f.from)) {
            let (head, written) = (text.get(..at).unwrap_or(""), format!("@{label} "));
            let caret = head.len() + written.len();
            self.close();
            return Outcome::Fill {
                text: format!("{head}{written}{rest}"),
                caret,
            };
        }
        if let Some(o) = self.run(&label, rows) {
            return o;
        }
        self.close();
        Outcome::Fill {
            text: format!("{label} {rest}"),
            caret: label.len() + 1,
        }
    }

    /// Show `message` in the list box in place of the rows, until the text changes or the input
    /// loses the keys.
    pub fn say(&mut self, message: String) {
        if !self.shows() {
            self.opened += 1;
        }
        // Shut, the `@word` query too: a late files answer must not replace the message.
        self.shut();
        self.message = Some(message);
        self.bump();
    }

    /// `slashRun` on `text`: `None` sends it as typed.
    fn run(&mut self, text: &str, rows: &[Row]) -> Option<Outcome> {
        match run(text, rows) {
            Run::Native(n) => {
                self.close();
                Some(Outcome::Native(n))
            }
            Run::Explain(m) => {
                self.say(m);
                Some(Outcome::Handled)
            }
            Run::Send => None,
        }
    }
}

/// A file of the daemon's answer as a row: its path, the typed letters lit, no note.
fn file_row(path: String, q: &str) -> Shown {
    Shown {
        matched: mention::matched(&path, q),
        row: Row {
            name: path.clone(),
            note: String::new(),
            kind: RowKind::File,
        },
        label: path,
    }
}

/// A shown row as the theme draws it: terminal-only rows dimmed, file rows without a note.
fn suggest_row(s: &Shown) -> SuggestRow {
    SuggestRow {
        label: s.label.clone().into(),
        matched: s.matched.clone(),
        note: (!s.row.note.is_empty()).then(|| s.row.note.clone().into()),
        dimmed: s.row.kind == RowKind::TerminalOnly,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slash_rows(commands: &[SlashCommand]) -> Vec<Row> {
        super::slash_rows(commands, Driver::Claude, "Claude")
    }

    fn cmd(name: &str) -> SlashCommand {
        SlashCommand {
            name: name.into(),
            description: None,
            argument_hint: None,
            is_skill: false,
            terminal_only: false,
        }
    }

    fn names(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.name.as_str()).collect()
    }

    fn shown_names(m: &SlashMenu) -> Vec<&str> {
        m.shown.iter().map(|s| s.row.name.as_str()).collect()
    }

    /// Claude's terminal commands mean nothing to another CLI, and what is sent is not sent to it.
    #[test]
    fn a_codex_chat_lists_compact_and_clerses_own() {
        let rows = super::slash_rows(&[], Driver::Codex, "Codex");
        let mut want = vec!["clear", "compact"];
        want.extend(NATIVES);
        assert_eq!(names(&rows), want);
        assert_eq!(rows[1].note, "sent to Codex");
    }

    /// Every command of the list in an Antigravity chat: Clerse's own work there, `/compact` does not
    /// (ADR 0035), and Claude's terminal commands are none of its.
    #[test]
    fn an_antigravity_chat_does_not_list_compact_and_explains_it_when_typed() {
        let rows = super::slash_rows(&[], Driver::Antigravity, "Antigravity");
        let mut m = SlashMenu::default();
        m.update("/", 1, &rows);
        assert_eq!(shown_names(&m), [&["clear"], &NATIVES[..]].concat());
        for name in shown_names(&m) {
            let own = Native::from_name(name).unwrap();
            assert_eq!(run(&format!("/{name}"), &rows), Run::Native(own));
        }
        m.update("/compact", 8, &rows);
        assert!(!m.shows(), "nothing to offer");
        let why = "/compact is not available with Antigravity";
        for typed in [
            "/compact",
            " /compact ",
            "/compact keep the tests",
            "/compact\nnow",
        ] {
            assert_eq!(run(typed, &rows), Run::Explain(why.into()), "{typed:?}");
        }
        for sent in ["/compacted", "compact", "about /compact", "/foo", "/vim"] {
            assert_eq!(run(sent, &rows), Run::Send, "{sent:?}");
        }
    }

    const NATIVES: [&str; 4] = ["model", "effort", "context", "usage"];

    #[test]
    fn before_any_process_the_list_is_clear_compact_the_shortcuts_then_terminal_only() {
        let rows = slash_rows(&[]);
        let mut want = vec!["clear", "compact"];
        want.extend(NATIVES);
        want.extend(TERMINAL_ONLY);
        assert_eq!(names(&rows), want);
        assert_eq!(rows[1].note, "sent to Claude");
        assert_eq!(rows[5].note, "opens Settings › Usage");
        assert!(
            rows[6..]
                .iter()
                .all(|r| r.kind == RowKind::TerminalOnly && r.note == "not supported in Clerse")
        );
    }

    #[test]
    fn the_chats_commands_go_between_compact_and_the_shortcuts_each_name_once() {
        let mut skill = cmd("simplify");
        skill.is_skill = true;
        skill.description = Some("Review changed code".into());
        let mut focus = cmd("focus");
        focus.terminal_only = true;
        let mut compact = cmd("compact");
        compact.description = Some("Clear history but keep a summary".into());
        let commands = [
            skill,
            cmd("clear"),
            cmd("cost"),
            compact,
            cmd("model"),
            cmd("verify"),
            cmd("config"),
            focus,
            cmd("context"),
        ];
        let rows = slash_rows(&commands);
        let mut want = vec!["clear", "compact", "simplify", "verify"];
        want.extend(NATIVES);
        want.push("focus");
        want.extend(TERMINAL_ONLY);
        assert_eq!(names(&rows), want, "/cost absent, natives and config once");
        assert_eq!(rows[1].note, "Clear history but keep a summary");
        assert_eq!(rows[2].note, "Review changed code");
        assert_eq!(rows[3].note, "sent to Claude");
        assert_eq!(rows[2].kind, RowKind::Pass);
        let config = rows.iter().find(|r| r.name == "config").unwrap();
        assert_eq!(config.kind, RowKind::TerminalOnly);
    }

    #[test]
    fn a_query_is_a_leading_slash_word_before_the_caret() {
        assert_eq!(query("/pl", 3).map(|q| q.q), Some("pl".into()));
        assert_eq!(query("/", 1).map(|q| q.q), Some("".into()));
        assert_eq!(query("/plan x", 7), None, "a space ends the word");
        assert_eq!(query("/plan x", 5).map(|q| q.q), Some("plan".into()));
        assert_eq!(query("x /pl", 5), None, "only at the start");
        assert_eq!(query("/a:b-c_d", 8).map(|q| q.q), Some("a:b-c_d".into()));
        assert_eq!(query("/é", 3), None);
        assert_eq!(query("/é", 2), None, "not on a char boundary");
    }

    #[test]
    fn prefix_matches_rank_before_substring_matches_in_list_order() {
        let rows = slash_rows(&[cmd("explain"), cmd("planner"), cmd("replay")]);
        let shown = rank(&rows, "PL");
        let got: Vec<_> = shown.iter().map(|s| s.row.name.as_str()).collect();
        assert_eq!(got, ["planner", "plan", "explain", "replay"]);
        assert_eq!(shown[0].label, "/planner");
        assert_eq!(shown[0].matched, 1..3);
        assert_eq!(shown[2].matched, 3..5, "/explain: the lit 'pl'");
        assert!(rank(&rows, "zzz").is_empty());
        assert_eq!(rank(&rows, "")[0].matched, 0..0);
        assert_eq!(rank(&rows, "").len(), rows.len());
    }

    #[test]
    fn the_lit_row_survives_a_refilter_clamped_and_resets_on_reopen() {
        let rows = slash_rows(&[]);
        let mut m = SlashMenu::default();
        m.update("/", 1, &rows);
        assert!(m.is_open());
        assert_eq!((m.cursor, m.opened), (0, 1));
        for _ in 0..4 {
            m.key("down", "/", &rows);
        }
        assert_eq!(m.cursor, 4);
        // Fewer rows: the index clamps to the last.
        m.update("/ex", 3, &rows);
        assert_eq!(shown_names(&m), ["exit", "context"]);
        assert_eq!(m.cursor, 1);
        // No match closes it; the next opening starts at the top.
        m.update("/exq", 4, &rows);
        assert!(!m.is_open());
        m.update("/ex", 3, &rows);
        assert_eq!((m.cursor, m.opened), (0, 2));
        // The same text and caret again (a repaint) changes nothing.
        m.key("down", "/ex", &rows);
        m.update("/ex", 3, &rows);
        assert_eq!(m.cursor, 1);
    }

    #[test]
    fn up_and_down_wrap_and_esc_closes_until_the_text_changes() {
        let rows = slash_rows(&[]);
        let mut m = SlashMenu::default();
        m.update("/pl", 3, &rows);
        assert_eq!(shown_names(&m), ["plan"]);
        m.update("/", 1, &rows);
        let n = m.shown.len();
        assert_eq!(m.key("up", "/", &rows), Some(Outcome::Handled));
        assert_eq!(m.cursor, n - 1);
        m.key("down", "/", &rows);
        assert_eq!(m.cursor, 0);
        assert_eq!(m.key("left", "/", &rows), None, "not the list's key");
        assert_eq!(m.key("escape", "/", &rows), Some(Outcome::Handled));
        assert!(!m.is_open());
        m.update("/", 1, &rows);
        assert!(!m.is_open(), "Esc holds until the text changes");
        assert_eq!(m.key("down", "/", &rows), None, "shut: history's key");
        m.update("/c", 2, &rows);
        assert!(m.is_open());
        // Leaving the input closes it; coming back looks afresh.
        m.blur();
        assert!(!m.shows());
        m.update("/c", 2, &rows);
        assert!(m.is_open());
    }

    #[test]
    fn enter_on_a_whole_command_runs_natives_explains_terminal_only_and_sends_the_rest() {
        let rows = slash_rows(&[cmd("simplify")]);
        assert_eq!(run("/model", &rows), Run::Native(Native::Model));
        assert_eq!(run("  /usage ", &rows), Run::Native(Native::Usage));
        assert_eq!(
            run("/vim", &rows),
            Run::Explain("/vim is not supported in Clerse (it only works in the terminal)".into())
        );
        for sent in ["/foo", "/simplify", "/cost", "/model now", "model", "/", ""] {
            assert_eq!(run(sent, &rows), Run::Send, "{sent:?}");
        }
        // Through the menu: the list is shut, so Enter is `slashRun`'s.
        let mut m = SlashMenu::default();
        assert_eq!(
            m.key("enter", "/model", &rows),
            Some(Outcome::Native(Native::Model))
        );
        assert_eq!(m.key("enter", "/foo", &rows), None);
        // "/vim" typed opens the list on its row; Esc shuts it, then Enter explains.
        m.update("/vim", 4, &rows);
        m.key("escape", "/vim", &rows);
        assert_eq!(m.key("enter", "/vim", &rows), Some(Outcome::Handled));
        assert_eq!(m.message.as_deref(), Some(not_supported("vim").as_str()));
        assert!(m.shows() && !m.is_open());
        // The message stays over a repaint, and goes when the text changes.
        m.update("/vim", 4, &rows);
        assert!(m.message.is_some());
        m.update("/vi", 3, &rows);
        assert!(m.message.is_none() && m.is_open());
    }

    #[test]
    fn the_rows_scroll_to_keep_the_lit_row_whole_and_the_view_draws_rows_or_the_message() {
        let rows = slash_rows(&[]);
        let mut m = SlashMenu::default();
        assert_eq!(m.view(), None);
        m.update("/", 1, &rows);
        for _ in 0..6 {
            m.key("down", "/", &rows);
        }
        // Row 6 of rows 29 px tall with 1 px gaps in a 168 px viewport: its foot, 209, less 168.
        assert_eq!(m.scroll, 41.);
        let Some(SuggestView {
            body:
                SuggestBody::Rows {
                    rows: drawn,
                    cursor,
                    scroll,
                },
            opened: 1,
        }) = m.view()
        else {
            panic!("{:?}", m.view())
        };
        assert_eq!((cursor, scroll, drawn.len()), (6, 41., rows.len()));
        assert_eq!(drawn[0].label.as_ref(), "/clear");
        assert!(drawn.last().unwrap().dimmed && !drawn[0].dimmed);
        m.key("down", "/", &rows);
        m.key("up", "/", &rows);
        m.key("up", "/", &rows);
        assert_eq!(
            m.scroll, 71.,
            "row 7 pulled it down; moving up inside the view keeps it"
        );
        m.update("/v", 2, &rows);
        m.key("enter", "/v", &rows);
        let Some(SuggestView {
            body: SuggestBody::Message(text),
            ..
        }) = m.view()
        else {
            panic!("{:?}", m.view())
        };
        assert_eq!(text.as_ref(), not_supported("vim"));
    }

    #[test]
    fn picking_a_pass_through_fills_slash_name_and_a_space_keeping_what_followed() {
        let rows = slash_rows(&[cmd("simplify")]);
        let mut m = SlashMenu::default();
        m.update("/sim tail", 4, &rows);
        assert_eq!(shown_names(&m), ["simplify"]);
        assert_eq!(
            m.key("tab", "/sim tail", &rows),
            Some(Outcome::Fill {
                text: "/simplify  tail".into(),
                caret: 10
            })
        );
        assert!(!m.is_open());
        // A picked shortcut runs; a picked terminal-only row explains.
        m.update("/mo", 3, &rows);
        assert_eq!(m.pick(0, "/mo", &rows), Outcome::Native(Native::Model));
        assert!(!m.shows());
        m.update("/vi", 3, &rows);
        assert_eq!(m.key("enter", "/vi", &rows), Some(Outcome::Handled));
        assert_eq!(m.message.as_deref(), Some(not_supported("vim").as_str()));
        assert_eq!(m.pick(9, "/vi", &rows), Outcome::Handled, "no such row");
    }

    fn paths(m: &SlashMenu) -> Vec<&str> {
        m.shown.iter().map(|s| s.label.as_str()).collect()
    }

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn an_at_word_is_a_file_query_anywhere_and_a_slash_word_only_at_the_start() {
        let at = |t: &str, c| query(t, c).map(|q| (q.kind, q.from, q.q));
        assert_eq!(at("@cr", 3), Some((Kind::File, 0, "cr".into())));
        assert_eq!(at("see @cr", 7), Some((Kind::File, 4, "cr".into())));
        assert_eq!(at("/plan @cr", 9), Some((Kind::File, 6, "cr".into())));
        assert_eq!(at("/pl", 3), Some((Kind::Slash, 0, "pl".into())));
        assert_eq!(at("me@host", 7), None);
    }

    #[test]
    fn typing_an_at_word_wants_its_files_once_and_the_answer_opens_the_list_in_the_daemons_order() {
        let mut m = SlashMenu::default();
        m.update("see @cr", 7, &[]);
        assert!(!m.is_open(), "nothing to show before an answer");
        assert_eq!(m.wants_files(), Some("cr"));
        assert!(!m.take_ask("c"), "not the letters now typed");
        assert!(m.take_ask("cr"));
        assert!(!m.take_ask("cr"), "asked once");
        assert_eq!(m.wants_files(), None);
        m.offer_files("cr", strs(&["src/zcr.rs", "crates/a.rs", "docs/cr.md"]));
        assert_eq!(paths(&m), ["src/zcr.rs", "crates/a.rs", "docs/cr.md"]);
        assert_eq!((m.kind(), m.cursor, m.opened), (Some(Kind::File), 0, 1));
        assert_eq!(
            m.shown
                .iter()
                .map(|s| s.matched.clone())
                .collect::<Vec<_>>(),
            [5..7, 0..2, 5..7],
            "the typed letters lit where each path has them"
        );
        let Some(SuggestView {
            body: SuggestBody::Rows { rows, .. },
            ..
        }) = m.view()
        else {
            panic!("{:?}", m.view())
        };
        assert!(rows.iter().all(|r| r.note.is_none() && !r.dimmed));
        // More typing: the list stays until the next answer, which is asked for in its turn.
        m.update("see @cra", 8, &[]);
        assert!(m.is_open());
        assert_eq!(m.wants_files(), Some("cra"));
        // The same letters again (the caret moved inside the word's text) ask nothing new.
        assert!(m.take_ask("cra"));
        m.update("see @cra", 8, &[]);
        assert_eq!(m.wants_files(), None);
    }

    #[test]
    fn a_late_files_answer_never_replaces_a_message_the_box_says() {
        // R-B4: `say` (e.g. the busy /clear refusal) left the `@word` query set, so its late
        // files answer could replace the message.
        let mut m = SlashMenu::default();
        m.update("@cr", 3, &[]);
        m.say("a turn is running".into());
        m.offer_files("cr", strs(&["crates/a.rs"]));
        assert_eq!(m.message.as_deref(), Some("a turn is running"));
        assert!(!m.is_open());
    }

    #[test]
    fn an_answer_for_other_letters_is_dropped_and_never_replaces_a_newer_list() {
        let mut m = SlashMenu::default();
        m.update("@c", 2, &[]);
        m.update("@cr", 3, &[]);
        m.offer_files("cr", strs(&["crates/a.rs"]));
        // The slower answer for "c" arrives after.
        m.offer_files("c", strs(&["a.c", "b.c"]));
        assert_eq!(paths(&m), ["crates/a.rs"]);
        // No `@word` any more (or the list was shut): a late answer opens nothing.
        m.update("@cr and", 7, &[]);
        m.offer_files("cr", strs(&["x"]));
        assert!(!m.is_open());
        m.update("@cr", 3, &[]);
        m.offer_files("cr", strs(&["x"]));
        m.key("escape", "@cr", &[]);
        m.offer_files("cr", strs(&["y"]));
        assert!(!m.is_open(), "Esc holds: a second answer opens nothing");
    }

    #[test]
    fn the_lit_row_stays_clamped_on_a_new_answer_and_an_empty_answer_shuts_the_list() {
        let mut m = SlashMenu::default();
        m.update("@s", 2, &[]);
        m.offer_files("s", strs(&["a", "b", "c"]));
        m.key("down", "@s", &[]);
        m.key("down", "@s", &[]);
        assert_eq!(m.cursor, 2);
        m.update("@sr", 3, &[]);
        m.offer_files("sr", strs(&["a", "b"]));
        assert_eq!((m.cursor, m.opened), (1, 1), "clamped, the same opening");
        m.update("@srz", 4, &[]);
        m.offer_files("srz", vec![]);
        assert!(!m.shows());
        // Typing on reopens it at the top, as a new opening.
        m.update("@sr", 3, &[]);
        m.offer_files("sr", strs(&["a", "b"]));
        assert_eq!((m.cursor, m.opened), (0, 2));
    }

    #[test]
    fn up_down_wrap_and_esc_closes_blur_closes_on_the_file_list_too() {
        let mut m = SlashMenu::default();
        m.update("@", 1, &[]);
        m.offer_files("", strs(&["a", "b", "c"]));
        assert_eq!(m.key("up", "@", &[]), Some(Outcome::Handled));
        assert_eq!(m.cursor, 2);
        assert_eq!(m.key("down", "@", &[]), Some(Outcome::Handled));
        assert_eq!(m.cursor, 0);
        assert_eq!(m.key("escape", "@", &[]), Some(Outcome::Handled));
        assert!(!m.is_open());
        m.update("@a", 2, &[]);
        m.offer_files("a", strs(&["a"]));
        m.blur();
        assert!(!m.shows());
    }

    #[test]
    fn picking_a_file_replaces_the_at_word_up_to_the_caret_and_leaves_the_caret_after_it() {
        let mut m = SlashMenu::default();
        let text = "see @cr and more";
        m.update(text, 7, &[]);
        m.offer_files("cr", strs(&["src/a.rs", "crates/b.rs"]));
        m.key("down", text, &[]);
        assert_eq!(
            m.key("enter", text, &[]),
            Some(Outcome::Fill {
                text: "see @crates/b.rs  and more".into(),
                caret: 17
            })
        );
        assert!(!m.shows());
        // Tab and a click pick the same way; a lone `@` at the start.
        m.update("@", 1, &[]);
        m.offer_files("", strs(&["a b.rs"]));
        assert_eq!(
            m.pick(0, "@", &[]),
            Outcome::Fill {
                text: "@a b.rs ".into(),
                caret: 8
            }
        );
        assert_eq!(m.pick(0, "@", &[]), Outcome::Handled, "shut: no row");
    }

    #[test]
    fn cached_query_reuses_arc_rows_and_refresh_cached_skips_unchanged_rev() {
        let rows_v1 = slash_rows(&[cmd("simplify"), cmd("superpowers:tdd")]);
        let mut m = SlashMenu::default();
        let v0 = m.version();

        // Typing normal prose while closed does not bump version.
        m.update_cached("hello", 5, &rows_v1, 1);
        assert_eq!(m.version(), v0);

        // Open `/` and capture the Arc pointer for query "".
        m.update_cached("/", 1, &rows_v1, 1);
        assert_ne!(m.version(), v0);
        let first_ptr = match m.view().unwrap().body {
            SuggestBody::Rows { rows, .. } => Arc::as_ptr(&rows) as *const SuggestRow,
            _ => panic!("expected rows"),
        };

        // Filter to `/s`, then backspace back to `/`: hits the per-query cache (same Arc).
        m.update_cached("/s", 2, &rows_v1, 1);
        m.update_cached("/", 1, &rows_v1, 1);
        let second_ptr = match m.view().unwrap().body {
            SuggestBody::Rows { rows, .. } => Arc::as_ptr(&rows) as *const SuggestRow,
            _ => panic!("expected rows"),
        };
        assert_eq!(first_ptr, second_ptr, "re-entering `/` reuses cached rows");

        // Same rev -> refresh_cached is a no-op.
        let v_before_noop = m.version();
        assert!(!m.refresh_cached(&rows_v1, 1));
        assert_eq!(m.version(), v_before_noop);

        // New rev with an added command -> refresh_cached invalidates cache and shows it.
        let rows_v2 = slash_rows(&[cmd("simplify"), cmd("superpowers:tdd"), cmd("verify")]);
        assert!(m.refresh_cached(&rows_v2, 2));
        assert_ne!(m.version(), v_before_noop);
        assert!(shown_names(&m).contains(&"verify"));
    }
}
