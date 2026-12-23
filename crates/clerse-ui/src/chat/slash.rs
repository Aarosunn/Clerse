//! The composer's suggestion list: the `/` menu and, in the same box, the `@file` list. Pure: the
//! workbench feeds it the text, the caret, the commands and the daemon's files (`project.files`),
//! and does what it answers.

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Handled,
    Fill { text: String, caret: usize },
    Native(Native),
}

#[derive(Clone, Debug, PartialEq)]
struct CachedQuery {
    shown: Arc<[Shown]>,
    suggest: Arc<[SuggestRow]>,
}

const QUERY_CACHE_CAP: usize = 64;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlashMenu {
    /// `None` when shut or when it shows a message.
    kind: Option<Kind>,
    /// The daemon's answers are kept only while they are for these letters.
    files: Option<Query>,
    asked: bool,
    pub shown: Arc<[Shown]>,
    suggest_rows: Arc<[SuggestRow]>,
    query_cache: HashMap<String, CachedQuery>,
    cache_rev: Option<u64>,
    pub cursor: usize,
    pub message: Option<String>,
    seen: Option<(String, usize)>,
    /// Keys the list's rise, so it plays once per opening.
    pub opened: u64,
    pub scroll: f32,
    /// Bumped whenever visible state changes.
    version: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SuggestBody {
    Rows {
        rows: Arc<[SuggestRow]>,
        cursor: usize,
        scroll: f32,
    },
    Message(SharedString),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SuggestView {
    pub body: SuggestBody,
    pub opened: u64,
}

impl SlashMenu {
    pub fn is_open(&self) -> bool {
        self.kind.is_some()
    }

    pub fn shows(&self) -> bool {
        self.is_open() || self.message.is_some()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    fn bump(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    /// Closes when the caret is not in a `/word` or nothing matches; a changed text drops a
    /// message.
    pub fn update(&mut self, text: &str, caret: usize, rows: &[Row]) {
        self.update_inner(text, caret, rows, None);
    }

    /// Like [`Self::update`], reusing the filter results of `rows_rev`.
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

    pub fn wants_files(&self) -> Option<&str> {
        self.files
            .as_ref()
            .filter(|_| !self.asked)
            .map(|q| q.q.as_str())
    }

    /// True once, and only if the caret is still in that `@word`.
    pub fn take_ask(&mut self, q: &str) -> bool {
        let due = self.wants_files() == Some(q);
        self.asked |= due;
        due
    }

    /// An answer for letters that are no longer the `@word` is dropped. An empty one shuts the
    /// list.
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

    fn follow(&mut self) {
        let zero = Bounds::default();
        let g = suggest_geom(zero, 0., self.shown.len(), SUGGEST_ROW_H, SUGGEST_MAX_ROWS);
        self.scroll = suggest_scroll(self.cursor, self.scroll, &g);
    }

    pub fn kind(&self) -> Option<Kind> {
        self.kind
    }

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

    /// It stays shut until the text changes.
    pub fn close(&mut self) {
        self.shut();
        if self.message.take().is_some() {
            self.bump();
        }
    }

    fn shut(&mut self) {
        if self.kind.take().is_some() {
            self.bump();
        }
        self.files = None;
    }

    pub fn blur(&mut self) {
        self.close();
        self.seen = None;
    }

    /// `None`: not the list's key, the input handles it.
    pub fn key(&mut self, key: &str, text: &str, rows: &[Row]) -> Option<Outcome> {
        if !self.is_open() {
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

    pub fn say(&mut self, message: String) {
        if !self.shows() {
            self.opened += 1;
        }
        // The `@word` query too: a late files answer must not replace the message.
        self.shut();
        self.message = Some(message);
        self.bump();
    }

    /// `None` sends it as typed.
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
