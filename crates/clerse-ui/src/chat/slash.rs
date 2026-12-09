//! The composer's `/` menu (artifact `index.html` 2629-2700: `SLASH_NATIVE`, `SLASH_PASS`,
//! `SLASH_NA`, `SLASH_ROWS`, `sugQuery`, `sugUpdate`, `slashRun`, `sugPick` and the keydown that
//! owns the keys while the list is open). Pure: the workbench feeds it the input's text and caret
//! and the chat's commands (`chat.commands`), and does what it answers; the composer draws it.
//!
//! Owner's order (2026-12-05): `/clear`, `/compact`, the chat's skills and custom commands, the
//! Clerse shortcuts (`/model`, `/effort`, `/plan`, `/context`, `/usage`), then terminal-only
//! commands last, dimmed. Unknown `/...` text is sent to Claude as typed; `/cost` is never listed
//! (it is sent as typed too).

use std::ops::Range;

use clerse_protocol::SlashCommand;
use clerse_theme::components::{SuggestRow, suggest_geom, suggest_scroll};
use clerse_theme::tokens::{SUGGEST_MAX_ROWS, SUGGEST_ROW_H};
use gpui::{Bounds, SharedString};

/// Commands that only work in Claude's terminal UI (the artifact's `SLASH_NA`). The CLI's own
/// `terminal_only` flags add to these; a name here is never a pass-through row even when the CLI
/// lists it as an ordinary command (it lists `config` and `mcp`, which need its TUI).
pub const TERMINAL_ONLY: [&str; 13] = [
    "login",
    "logout",
    "memory",
    "config",
    "doctor",
    "mcp",
    "permissions",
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
/// The note of a pass-through command the CLI gave no description for.
const SENT: &str = "sent to Claude";
/// The note of a terminal-only row.
const NOT_HERE: &str = "not supported in Clerse";

/// A Clerse shortcut: typed in full or picked, it opens something in Clerse instead of reaching
/// Claude (`SLASH_NATIVE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Native {
    Clear,
    Model,
    Effort,
    Plan,
    Context,
    Usage,
}

impl Native {
    /// The shortcuts listed after the chat's own commands (`/clear` is listed first).
    const AFTER: [Native; 5] = [
        Native::Model,
        Native::Effort,
        Native::Plan,
        Native::Context,
        Native::Usage,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Native::Clear => "clear",
            Native::Model => "model",
            Native::Effort => "effort",
            Native::Plan => "plan",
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
            Native::Plan => "switches Plan mode",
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
/// owner's order; each name once.
pub fn slash_rows(commands: &[SlashCommand]) -> Vec<Row> {
    let terminal = |c: &SlashCommand| c.terminal_only || TERMINAL_ONLY.contains(&c.name.as_str());
    let native = |n: Native| Row {
        name: n.name().into(),
        note: n.note().into(),
        kind: RowKind::Native(n),
    };
    let pass = |name: &str, description: Option<&String>| Row {
        name: name.into(),
        note: description.cloned().unwrap_or_else(|| SENT.into()),
        kind: RowKind::Pass,
    };
    let compact = commands.iter().find(|c| c.name == COMPACT);
    let mut rows = vec![
        native(Native::Clear),
        pass(COMPACT, compact.and_then(|c| c.description.as_ref())),
    ];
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
    for name in reported.chain(TERMINAL_ONLY) {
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

/// Which list is open. C22u adds `@` (file completion) to the same list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Slash,
}

/// What the list completes (`sugQuery`): the leading `/word` just before the caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub kind: Kind,
    /// Byte offset where the completed text starts (the `/`).
    pub from: usize,
    /// The typed letters after the `/`.
    pub q: String,
}

/// The letters a command name is made of (the artifact's `[\w:-]`; JS `\w` is ASCII).
fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-')
}

/// The query at `caret` in `text`, if the text before the caret is `/` and name letters only.
pub fn query(text: &str, caret: usize) -> Option<Query> {
    let before = text.get(..caret)?;
    let q = before.strip_prefix('/')?;
    q.chars().all(name_char).then(|| Query {
        kind: Kind::Slash,
        from: 0,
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

/// What the list box says when the daemon refused `/clear` because a turn is running.
pub const CLEAR_BUSY: &str = "a turn is running: stop it first, then /clear";

/// What Enter on a whole `/command` does (`slashRun`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    /// A Clerse shortcut: run it here, nothing is sent.
    Native(Native),
    /// A terminal-only command: this message shows, nothing is sent.
    TerminalOnly(String),
    /// Anything else (a pass-through, an unknown command, plain text): sent to Claude as typed.
    Send,
}

/// Enter on `text` (`slashRun`): only a lone `/name` (surrounding spaces ignored) is ever kept
/// from Claude.
pub fn run(text: &str, rows: &[Row]) -> Run {
    let Some(name) = text.trim().strip_prefix('/') else {
        return Run::Send;
    };
    if name.is_empty() || !name.chars().all(name_char) {
        return Run::Send;
    }
    match rows.iter().find(|r| r.name == name).map(|r| r.kind) {
        Some(RowKind::Native(n)) => Run::Native(n),
        Some(RowKind::TerminalOnly) => Run::TerminalOnly(not_supported(name)),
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

/// The `/` list's state for the composer that has the keys.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlashMenu {
    /// Open on this kind (`sug.kind`); `None` when shut or when it shows a message.
    kind: Option<Kind>,
    /// The rows matching what is typed (open only).
    pub shown: Vec<Shown>,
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
}

/// What the composer draws for the list.
#[derive(Clone, Debug, PartialEq)]
pub enum SuggestBody {
    Rows {
        rows: Vec<SuggestRow>,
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

    /// The input's text or caret may have changed (`sugUpdate`): re-filter, or close when the
    /// caret is not in a `/word` or nothing matches. The lit row stays where it was (clamped)
    /// while the same kind of list stays open. A changed text drops a message.
    pub fn update(&mut self, text: &str, caret: usize, rows: &[Row]) {
        let now = (text.to_string(), caret);
        if self.seen.as_ref() == Some(&now) {
            return;
        }
        self.seen = Some(now);
        let showed = self.shows();
        self.message = None;
        let Some(q) = query(text, caret) else {
            self.kind = None;
            return;
        };
        let shown = rank(rows, &q.q);
        if shown.is_empty() {
            self.kind = None;
            return;
        }
        self.cursor = if self.kind == Some(q.kind) {
            self.cursor.min(shown.len() - 1)
        } else {
            0
        };
        self.kind = Some(q.kind);
        self.shown = shown;
        if !showed {
            self.opened += 1;
            self.scroll = 0.;
        }
        self.follow();
    }

    /// What the composer draws, if anything.
    pub fn view(&self) -> Option<SuggestView> {
        let body = if let Some(m) = &self.message {
            SuggestBody::Message(m.clone().into())
        } else if self.is_open() {
            SuggestBody::Rows {
                rows: self.shown.iter().map(suggest_row).collect(),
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

    /// The rows changed (the chat's commands arrived): an open list re-filters the same text.
    pub fn refresh(&mut self, rows: &[Row]) {
        if self.is_open()
            && let Some((text, caret)) = self.seen.take()
        {
            self.update(&text, caret, rows);
        }
    }

    /// Esc: shut the list. It stays shut until the text changes.
    pub fn close(&mut self) {
        self.kind = None;
        self.message = None;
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
        Some(Outcome::Handled)
    }

    /// Row `i` was picked (Enter, Tab or a click) with `text` in the input (`sugPick`). A
    /// pass-through fills `/<name> ` before what followed the caret; the caret goes after it.
    pub fn pick(&mut self, i: usize, text: &str, rows: &[Row]) -> Outcome {
        let Some(s) = self.shown.get(i) else {
            return Outcome::Handled;
        };
        let label = s.label.clone();
        if let Some(o) = self.run(&label, rows) {
            return o;
        }
        let caret = self.seen.as_ref().map_or(text.len(), |(_, c)| *c);
        let rest = text.get(caret..).unwrap_or("");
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
        self.kind = None;
        self.message = Some(message);
    }

    /// `slashRun` on `text`: `None` sends it as typed.
    fn run(&mut self, text: &str, rows: &[Row]) -> Option<Outcome> {
        match run(text, rows) {
            Run::Native(n) => {
                self.close();
                Some(Outcome::Native(n))
            }
            Run::TerminalOnly(m) => {
                self.say(m);
                Some(Outcome::Handled)
            }
            Run::Send => None,
        }
    }
}

/// A shown row as the theme draws it: terminal-only rows dimmed.
fn suggest_row(s: &Shown) -> SuggestRow {
    SuggestRow {
        label: s.label.clone().into(),
        matched: s.matched.clone(),
        note: Some(s.row.note.clone().into()),
        dimmed: s.row.kind == RowKind::TerminalOnly,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    const NATIVES: [&str; 5] = ["model", "effort", "plan", "context", "usage"];

    #[test]
    fn before_any_process_the_list_is_clear_compact_the_shortcuts_then_terminal_only() {
        let rows = slash_rows(&[]);
        let mut want = vec!["clear", "compact"];
        want.extend(NATIVES);
        want.extend(TERMINAL_ONLY);
        assert_eq!(names(&rows), want);
        assert_eq!(rows[1].note, "sent to Claude");
        assert_eq!(rows[6].note, "opens Settings › Usage");
        assert!(
            rows[7..]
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
        assert_eq!(run("/plan", &rows), Run::Native(Native::Plan));
        assert_eq!(run("  /usage ", &rows), Run::Native(Native::Usage));
        assert_eq!(
            run("/vim", &rows),
            Run::TerminalOnly(
                "/vim is not supported in Clerse (it only works in the terminal)".into()
            )
        );
        for sent in ["/foo", "/simplify", "/cost", "/plan now", "plan", "/", ""] {
            assert_eq!(run(sent, &rows), Run::Send, "{sent:?}");
        }
        // Through the menu: the list is shut, so Enter is `slashRun`'s.
        let mut m = SlashMenu::default();
        assert_eq!(
            m.key("enter", "/plan", &rows),
            Some(Outcome::Native(Native::Plan))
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
        // Row 6 of rows 27 px tall with 1 px gaps: one row's pitch down.
        assert_eq!(m.scroll, 28.);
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
        assert_eq!((cursor, scroll, drawn.len()), (6, 28., rows.len()));
        assert_eq!(drawn[0].label.as_ref(), "/clear");
        assert!(drawn.last().unwrap().dimmed && !drawn[0].dimmed);
        m.key("down", "/", &rows);
        m.key("up", "/", &rows);
        m.key("up", "/", &rows);
        assert_eq!(
            m.scroll, 56.,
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
        m.update("/pl", 3, &rows);
        assert_eq!(m.pick(0, "/pl", &rows), Outcome::Native(Native::Plan));
        assert!(!m.shows());
        m.update("/vi", 3, &rows);
        assert_eq!(m.key("enter", "/vi", &rows), Some(Outcome::Handled));
        assert_eq!(m.message.as_deref(), Some(not_supported("vim").as_str()));
        assert_eq!(m.pick(9, "/vi", &rows), Outcome::Handled, "no such row");
    }
}
