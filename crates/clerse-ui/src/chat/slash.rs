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

mod commands;
pub use commands::*;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use super::mention;
use crate::derive::agent_name;
use clerse_protocol::{Driver, SlashCommand};
use clerse_theme::components::{SuggestRow, suggest_geom, suggest_scroll};
use clerse_theme::tokens::{SUGGEST_MAX_ROWS, SUGGEST_ROW_H};
use gpui::{Bounds, SharedString};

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

    /// Command `lit` is the lit row again, wherever it stands by now: Enter picks what was lit
    /// before the rows changed.
    fn light(&mut self, lit: Option<String>) {
        let at = lit.and_then(|lit| self.shown.iter().position(|s| s.label == lit));
        if let Some(at) = at.filter(|_| self.is_open()) {
            self.cursor = at;
            self.follow();
            self.bump();
        }
    }

    fn lit(&self) -> Option<String> {
        self.shown.get(self.cursor).map(|s| s.label.clone())
    }

    /// The rows changed (the chat's commands arrived): an open `/` list re-filters the same text.
    pub fn refresh(&mut self, rows: &[Row]) {
        self.query_cache.clear();
        self.cache_rev = None;
        if self.kind == Some(Kind::Slash)
            && let Some((text, caret)) = self.seen.take()
        {
            let lit = self.lit();
            self.update(&text, caret, rows);
            self.light(lit);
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
            let lit = self.lit();
            self.update_cached(&text, caret, rows, rows_rev);
            self.light(lit);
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
mod tests;
