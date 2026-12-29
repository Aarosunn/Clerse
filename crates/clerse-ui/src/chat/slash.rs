mod commands;
pub use commands::*;
pub mod sessions;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use super::mention;
use crate::derive::agent_name;
use clerse_protocol::{Driver, ProjectFiles, SlashCommand};
use clerse_theme::components::{
    SuggestKind, SuggestRow, SuggestScroll, suggest_geom, suggest_scroll,
};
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
const FILES_CUT: &str = "Not all files are listed";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlashMenu {
    kind: Option<Kind>,
    listed: String,
    files: Option<Query>,
    asked: bool,
    pub shown: Arc<[Shown]>,
    suggest_rows: Arc<[SuggestRow]>,
    query_cache: HashMap<String, CachedQuery>,
    cache_rev: Option<u64>,
    pub cursor: usize,
    pub message: Option<String>,
    seen: Option<(String, usize)>,
    pub opened: u64,
    pub scroll: SuggestScroll,
    version: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SuggestBody {
    Rows {
        rows: Arc<[SuggestRow]>,
        cursor: usize,
        scroll: SuggestScroll,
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

    pub fn update(&mut self, text: &str, caret: usize, rows: &[Row], rows_rev: u64) {
        let now = (text.to_string(), caret);
        if self.seen.as_ref() == Some(&now) {
            return;
        }
        self.seen = Some(now);
        let showed = self.shows();
        self.unsay();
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
        if !showed {
            self.open_anew();
        }
        self.list(q, shown, suggest);
    }

    fn open_anew(&mut self) {
        self.opened += 1;
        self.scroll = SuggestScroll::default();
    }

    fn list(&mut self, q: Query, shown: Arc<[Shown]>, suggest: Arc<[SuggestRow]>) {
        let same_kind = self.kind == Some(q.kind);
        let same_query = same_kind && self.listed == q.q;
        let whole_name = q.kind == Kind::Slash
            && (shown.first()).is_some_and(|s| s.row.name.eq_ignore_ascii_case(&q.q));
        let cursor = match same_kind && (same_query || !whole_name) {
            true => self.cursor.min(shown.len().saturating_sub(1)),
            false => 0,
        };
        let stays = same_query && self.cursor == cursor;
        self.cursor = cursor;
        self.kind = Some(q.kind);
        self.listed = q.q;
        self.shown = shown;
        self.suggest_rows = suggest;
        if !same_query {
            self.scroll.back_to_top();
        }
        if !stays {
            self.follow();
        }
        self.bump();
    }

    fn rank_cached(
        &mut self,
        rows: &[Row],
        q: &str,
        rows_rev: u64,
    ) -> (Arc<[Shown]>, Arc<[SuggestRow]>) {
        if self.cache_rev != Some(rows_rev) {
            self.query_cache.clear();
            self.cache_rev = Some(rows_rev);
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

    pub fn take_ask(&mut self, q: &str) -> bool {
        let due = self.wants_files() == Some(q);
        self.asked |= due;
        due
    }

    pub fn offer_files(&mut self, q: &str, answer: ProjectFiles) {
        let Some(asked) = self.files.clone().filter(|f| f.q == q) else {
            return;
        };
        let showed = self.shows();
        let shown: Arc<[Shown]> = answer.files.into_iter().map(|p| file_row(p, q)).collect();
        if shown.is_empty() && !answer.truncated {
            self.shown = shown;
            self.suggest_rows = Arc::from([]);
            if self.kind.take().is_some() {
                self.bump();
            }
            return;
        }
        if !showed {
            self.open_anew();
        }
        let cut = answer.truncated.then(files_cut_row);
        let suggest = shown.iter().map(suggest_row).chain(cut).collect();
        self.list(asked, shown, suggest);
    }

    pub fn view(&self) -> Option<SuggestView> {
        let body = if let Some(m) = &self.message {
            SuggestBody::Message(m.clone().into())
        } else if self.is_open() {
            SuggestBody::Rows {
                rows: self.suggest_rows.clone(),
                cursor: self.cursor,
                scroll: self.scroll.clone(),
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
        let rows = self.suggest_rows.len();
        let g = suggest_geom(zero, 0., rows, SUGGEST_ROW_H, SUGGEST_MAX_ROWS);
        let reveal = match self.cursor + 1 == self.shown.len() {
            true => rows - 1,
            false => self.cursor,
        };
        (self.scroll).go(suggest_scroll(reveal, self.scroll.at(), &g));
    }

    pub fn kind(&self) -> Option<Kind> {
        self.kind
    }

    fn light(&mut self, lit: Option<String>) {
        let at = lit.and_then(|lit| self.shown.iter().position(|s| s.label == lit));
        if let Some(at) = at.filter(|at| self.is_open() && *at != self.cursor) {
            self.cursor = at;
            self.follow();
            self.bump();
        }
    }

    fn lit(&self) -> Option<String> {
        self.shown.get(self.cursor).map(|s| s.label.clone())
    }

    pub fn refresh(&mut self, rows: &[Row], rows_rev: u64) -> bool {
        if self.cache_rev == Some(rows_rev) {
            return false;
        }
        self.query_cache.clear();
        self.cache_rev = Some(rows_rev);
        if self.kind == Some(Kind::Slash)
            && let Some((text, caret)) = self.seen.take()
        {
            let lit = self.lit();
            self.update(&text, caret, rows, rows_rev);
            self.light(lit);
            return true;
        }
        false
    }

    pub fn close(&mut self) {
        self.shut();
        self.unsay();
    }

    pub fn unsay(&mut self) {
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

    pub fn key(&mut self, key: &str, text: &str, rows: &[Row]) -> Option<Outcome> {
        if !self.is_open() {
            return (key == "enter").then(|| self.run(text, rows)).flatten();
        }
        let n = self.shown.len();
        if n == 0 && key != "escape" {
            return (key == "enter").then(|| self.run(text, rows)).flatten();
        }
        match key {
            "down" => self.cursor = (self.cursor + 1) % n,
            "up" => self.cursor = (self.cursor + n - 1) % n,
            "enter" if self.shown[self.cursor].label == text => return self.run(text, rows),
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
        self.shut();
        self.message = Some(message);
        self.bump();
    }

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
        kind: match s.row.kind {
            RowKind::TerminalOnly => SuggestKind::Dimmed,
            _ => SuggestKind::Choice,
        },
    }
}

fn files_cut_row() -> SuggestRow {
    SuggestRow {
        label: FILES_CUT.into(),
        matched: 0..0,
        note: None,
        kind: SuggestKind::Note,
    }
}

#[cfg(test)]
mod tests;
