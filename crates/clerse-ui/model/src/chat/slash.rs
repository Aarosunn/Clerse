mod commands;
pub use commands::*;
pub mod sessions;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use super::mention;
use crate::derive::agent_name;
use clerse_protocol::{AccountId, Driver, NodeId, ProjectFiles, Session, SlashCommand};
use clerse_theme::components::{
    SuggestKind, SuggestRow, SuggestScroll, suggest_geom, suggest_scroll,
};
use clerse_theme::tokens::{SUGGEST_MAX_ROWS, SUGGEST_ROW_H};
use gpui::{Bounds, SharedString};
use sessions::OtherChats;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Handled,
    Fill {
        text: String,
        caret: usize,
    },
    Native(Native),
    OpenSession {
        account_id: AccountId,
        session_id: String,
        typed: String,
        rest: String,
    },
    WipeOthers(Vec<NodeId>),
}

#[derive(Clone, Debug, PartialEq)]
struct CachedQuery {
    shown: Arc<[Shown]>,
    suggest: Arc<[SuggestRow]>,
}

const QUERY_CACHE_CAP: usize = 64;
const FILES_CUT: &str = "Not all files are listed";
const NO_MATCH: &str = "No session matches";
const NO_SESSIONS: &str = "No Claude Code sessions in this folder";
const NO_CHAT_MATCHES: &str = "No chat matches";
const NO_OTHER_CHAT: &str = "No other chat in this folder";

#[derive(Clone, Debug, PartialEq)]
enum Talks {
    Sessions(Sessions),
    Chats { words: String },
}

#[derive(Clone, Debug, PartialEq)]
struct Sessions {
    words: String,
    read: Option<Read>,
}

#[derive(Clone, Debug, PartialEq)]
struct Read {
    list: Result<Vec<Session>, String>,
    now_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Work {
    Reply,
    Agent,
    Shell,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub words: String,
    pub until_over: Option<(NodeId, Work)>,
}

impl From<String> for Said {
    fn from(words: String) -> Self {
        Said {
            words,
            until_over: None,
        }
    }
}

pub fn words_of(said: &[Said]) -> String {
    let words: Vec<&str> = said.iter().map(|s| s.words.as_str()).collect();
    words.join(" ")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlashMenu {
    kind: Option<Kind>,
    listed: String,
    files: Option<Query>,
    asked: bool,
    talks: Option<Talks>,
    others: OtherChats,
    others_at_ms: i64,
    pub shown: Arc<[Shown]>,
    suggest_rows: Arc<[SuggestRow]>,
    query_cache: HashMap<String, CachedQuery>,
    cache_rev: Option<u64>,
    pub cursor: Option<usize>,
    said: Vec<Said>,
    seen: Option<(String, usize)>,
    pub opened: u64,
    pub scroll: SuggestScroll,
    version: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SuggestBody {
    Rows {
        rows: Arc<[SuggestRow]>,
        cursor: Option<usize>,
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
        self.is_open() || !self.said.is_empty()
    }

    pub fn message(&self) -> Option<String> {
        (!self.said.is_empty()).then(|| words_of(&self.said))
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
        if let Some(words) = sessions::query(text, caret) {
            return self.follow_sessions(words, showed);
        }
        if let Some(words) = sessions::wipe_query(text) {
            return self.list_chats(words, showed);
        }
        self.talks = None;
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
            && (shown.first()).is_some_and(|s| s.by_short || s.row.name.eq_ignore_ascii_case(&q.q));
        let cursor = match same_kind && (same_query || !whole_name) {
            true => (self.cursor.unwrap_or(0)).min(shown.len().saturating_sub(1)),
            false => 0,
        };
        let erases = |s: &Shown| s.row.kind == RowKind::Native(Native::WipeNow);
        let cursor = match shown.get(cursor).is_some_and(erases) && !same_query {
            true => 0,
            false => cursor,
        };
        let stays = same_query && self.cursor == Some(cursor);
        self.cursor = Some(cursor);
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

    fn follow_sessions(&mut self, words: &str, showed: bool) {
        self.files = None;
        let read = match self.talks.take() {
            Some(Talks::Sessions(s)) => s.read,
            _ => None,
        };
        let words = words.to_string();
        self.talks = Some(Talks::Sessions(Sessions { words, read }));
        self.list_sessions(showed);
    }

    fn list_sessions(&mut self, showed: bool) {
        let Some(Talks::Sessions(Sessions { words, read })) = &self.talks else {
            return;
        };
        let found = read.as_ref().map(|read| match &read.list {
            Err(why) => Err(why.clone()),
            Ok(list) if list.is_empty() => Err(NO_SESSIONS.into()),
            Ok(list) => match sessions::rows(list, words, read.now_ms) {
                rows if rows.is_empty() => Err(NO_MATCH.into()),
                rows => Ok(rows),
            },
        });
        let q = Query {
            kind: Kind::Session,
            from: 0,
            q: words.clone(),
        };
        if !showed && found.is_some() {
            self.open_anew();
        }
        match found {
            Some(Ok(rows)) => {
                let suggest = rows.iter().map(|r| r.drawn.clone()).collect();
                self.list(q, rows.into_iter().map(session_row).collect(), suggest);
            }
            none => {
                self.kind = None;
                self.said = none
                    .and_then(Result::err)
                    .map(Said::from)
                    .into_iter()
                    .collect();
                self.bump();
            }
        }
    }

    pub fn wants_sessions(&self) -> bool {
        matches!(&self.talks, Some(Talks::Sessions(s)) if s.read.is_none())
    }

    pub fn offer_sessions(&mut self, list: Result<Vec<Session>, String>, now_ms: i64) {
        let showed = self.shows();
        if let Some(Talks::Sessions(s)) = &mut self.talks {
            s.read = Some(Read { list, now_ms });
            self.list_sessions(showed);
        }
    }

    pub fn lists_chats(&self) -> bool {
        matches!(self.talks, Some(Talks::Chats { .. }))
    }

    fn lists(&self, words: &str) -> bool {
        matches!(&self.talks, Some(Talks::Chats { words: w }) if w == words)
    }

    pub fn know_others(&mut self, others: OtherChats, now_ms: i64) {
        if self.lists_chats() && self.others == others {
            return;
        }
        (self.others, self.others_at_ms) = (others, now_ms);
        if let Some(Talks::Chats { words }) = &self.talks {
            self.list_chats(words.clone(), self.shows());
        }
    }

    fn list_chats(&mut self, words: String, showed: bool) {
        self.files = None;
        let was = (self.lit_chat(), self.cursor);
        let same_words = self.lists(&words);
        let ids = sessions::ids(&words);
        let named = ids.as_ref().map(|ids| self.others.of_ids(ids));
        let found = match named {
            Some(Ok(chats)) => sessions::wipe_rows(&chats, "", self.others_at_ms),
            Some(Err(why)) => return self.no_chats(words, why, showed),
            None => sessions::wipe_rows(&self.others.list, &words, self.others_at_ms),
        };
        if found.is_empty() {
            let why = if words.is_empty() {
                NO_OTHER_CHAT
            } else {
                NO_CHAT_MATCHES
            };
            return self.no_chats(words, why.into(), showed);
        }
        if !showed {
            self.open_anew();
        }
        let words_deleted = words.is_empty() && !same_words;
        let still_lit = (was.0.filter(|_| !words_deleted)).and_then(|chat| place_of(chat, &found));
        self.cursor = match (ids, still_lit) {
            (Some(_), _) => None,
            (None, None) if !same_words && !words.is_empty() => Some(0),
            (None, still_lit) => still_lit,
        };
        self.said.clear();
        self.kind = Some(Kind::Chat);
        self.shown = Arc::from([]);
        self.suggest_rows = found.into();
        self.talks = Some(Talks::Chats { words });
        if !same_words {
            self.scroll.back_to_top();
        }
        if !same_words || self.cursor != was.1 {
            self.follow();
        }
        self.bump();
    }

    fn no_chats(&mut self, words: String, why: String, showed: bool) {
        if !showed {
            self.open_anew();
        }
        self.kind = None;
        self.said = vec![why.into()];
        self.talks = Some(Talks::Chats { words });
        self.bump();
    }

    pub fn lit_chat(&self) -> Option<NodeId> {
        let at = self.cursor.filter(|_| self.kind == Some(Kind::Chat))?;
        self.suggest_rows.get(at)?.chat
    }

    fn names_ids(&self) -> bool {
        matches!(&self.talks, Some(Talks::Chats { words }) if sessions::ids(words).is_some())
    }

    pub fn light_chat(&mut self, chat: NodeId) {
        let at = place_of(chat, &self.suggest_rows);
        if at.is_some() && self.kind == Some(Kind::Chat) && !self.names_ids() {
            self.cursor = at;
            self.bump();
        }
    }

    pub fn light_none(&mut self) {
        self.cursor = None;
        self.bump();
    }

    pub fn pick_chat(&self, chat: NodeId) -> Outcome {
        let there = place_of(chat, &self.suggest_rows);
        match there.filter(|_| self.kind == Some(Kind::Chat)) {
            Some(_) => Outcome::WipeOthers(vec![chat]),
            None => Outcome::Handled,
        }
    }

    fn key_in_chats(&mut self, key: &str, words: String) -> Option<Outcome> {
        let n = self.suggest_rows.len();
        match (key, self.kind) {
            ("enter", Some(Kind::Chat)) if self.lists(&words) => {
                return Some(self.enter_in_chats(&words));
            }
            ("enter", _) => self.list_chats(words, self.shows()),
            ("down" | "up", Some(_)) if !self.names_ids() => {
                self.cursor = Some(match (key, self.cursor) {
                    ("down", at) => at.map_or(0, |at| (at + 1) % n),
                    (_, at) => (at.unwrap_or(0) + n - 1) % n,
                });
                self.follow();
                self.bump();
            }
            ("escape", Some(_)) => self.close(),
            ("down" | "up" | "tab", Some(_)) => {}
            _ => return None,
        }
        Some(Outcome::Handled)
    }

    fn enter_in_chats(&mut self, words: &str) -> Outcome {
        let Some(ids) = sessions::ids(words) else {
            let lit = self.lit_chat();
            return lit.map_or(Outcome::Handled, |chat| Outcome::WipeOthers(vec![chat]));
        };
        match self.others.of_ids(&ids) {
            Ok(chats) => Outcome::WipeOthers(chats.iter().map(|c| c.chat).collect()),
            Err(why) => {
                self.say(why);
                Outcome::Handled
            }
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
        let shown: Arc<[Shown]> = (answer.files.into_iter().zip(0..))
            .map(|(shown, i)| file_row(shown, answer.paths.get(&i), q))
            .collect();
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
        let body = if let Some(m) = self.message() {
            SuggestBody::Message(m.into())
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
        let Some(cursor) = self.cursor else { return };
        let reveal = match cursor + 1 == self.shown.len() {
            true => rows - 1,
            false => cursor,
        };
        (self.scroll).go(suggest_scroll(reveal, self.scroll.at(), &g));
    }

    pub fn kind(&self) -> Option<Kind> {
        self.kind
    }

    fn light(&mut self, lit: Option<String>) {
        let at = lit.and_then(|lit| self.shown.iter().position(|s| s.label == lit));
        if let Some(at) = at.filter(|at| self.is_open() && Some(*at) != self.cursor) {
            self.cursor = Some(at);
            self.follow();
            self.bump();
        }
    }

    fn lit(&self) -> Option<String> {
        self.shown.get(self.cursor?).map(|s| s.label.clone())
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

    fn unsay(&mut self) {
        self.keep_said(|_| false);
    }

    pub fn unsay_ended(&mut self, still: impl Fn(NodeId, Work) -> bool) {
        self.keep_said(|s| s.until_over.is_none_or(|(chat, work)| still(chat, work)));
    }

    fn keep_said(&mut self, stays: impl Fn(&Said) -> bool) {
        let before = self.said.len();
        self.said.retain(stays);
        if self.said.len() != before {
            self.bump();
        }
    }

    fn shut(&mut self) {
        if self.kind.take().is_some() {
            self.bump();
        }
        self.files = None;
        self.talks = None;
    }

    pub fn blur(&mut self) {
        self.close();
        self.seen = None;
    }

    fn looks_for_sessions(&self, text: &str) -> Option<String> {
        let caret = self.seen.as_ref().map_or(text.len(), |(_, c)| *c);
        let words = sessions::query(text, caret).or_else(|| sessions::query(text, text.len()))?;
        Some(words.to_string())
    }

    pub fn key(&mut self, key: &str, text: &str, rows: &[Row]) -> Option<Outcome> {
        if key == "enter"
            && self.kind != Some(Kind::Session)
            && let Some(words) = self.looks_for_sessions(text)
        {
            self.follow_sessions(&words, self.shows());
            return Some(Outcome::Handled);
        }
        if let Some(words) = sessions::wipe_query(text)
            && (key != "enter" || !words.is_empty() || self.lit_chat().is_some())
        {
            return self.key_in_chats(key, words);
        }
        if !self.is_open() {
            return (key == "enter").then(|| self.run(text, rows)).flatten();
        }
        let n = self.shown.len();
        if n == 0 && key != "escape" {
            return (key == "enter").then(|| self.run(text, rows)).flatten();
        }
        let at = self.cursor.unwrap_or(0);
        match key {
            "down" => self.cursor = Some((at + 1) % n),
            "up" => self.cursor = Some((at + n - 1) % n),
            "enter" if self.shown[at].is_typed(text) => return self.run(text, rows),
            "enter" | "tab" => return Some(self.pick(at, text, rows)),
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
        if s.row.kind == RowKind::Native(Native::WipeNow)
            && text.split_whitespace().nth(1).is_some()
        {
            self.say(WIPE_NOW_TAKES_NO_WORDS.into());
            return Outcome::Handled;
        }
        let label = s.label.clone();
        let caret = self.seen.as_ref().map_or(text.len(), |(_, c)| *c);
        let rest = text.get(caret..).unwrap_or("");
        if let (Some(Kind::File), Some(at)) = (self.kind, self.files.as_ref().map(|f| f.from)) {
            let (head, written) = (text.get(..at).unwrap_or(""), format!("@{} ", s.row.name));
            let caret = head.len() + written.len();
            self.close();
            return Outcome::Fill {
                text: format!("{head}{written}{rest}"),
                caret,
            };
        }
        if let RowKind::Session(account_id) = s.row.kind {
            let session_id = s.row.name.clone();
            self.close();
            return Outcome::OpenSession {
                account_id,
                session_id,
                typed: text.get(..caret).unwrap_or(text).to_string(),
                rest: rest.to_string(),
            };
        }
        if s.row.kind != RowKind::Native(Native::Resume)
            && let Some(o) = self.run(&label, rows)
        {
            return o;
        }
        self.close();
        Outcome::Fill {
            text: format!("{label} {rest}"),
            caret: label.len() + 1,
        }
    }

    pub fn say(&mut self, message: String) {
        self.say_refused(vec![message.into()]);
    }

    pub fn say_refused(&mut self, said: Vec<Said>) {
        if !self.shows() {
            self.opened += 1;
        }
        self.shut();
        self.said = said;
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

fn file_row(shown: String, written: Option<&String>, q: &str) -> Shown {
    Shown {
        matched: mention::matched(&shown, q),
        row: Row {
            name: written.unwrap_or(&shown).clone(),
            note: String::new(),
            kind: RowKind::File,
        },
        label: shown,
        by_short: false,
    }
}

fn session_row(r: sessions::SessionRow) -> Shown {
    Shown {
        matched: r.drawn.matched,
        row: Row {
            name: r.session_id,
            note: String::new(),
            kind: RowKind::Session(r.account_id),
        },
        label: r.drawn.label.to_string(),
        by_short: false,
    }
}

impl Shown {
    fn is_typed(&self, text: &str) -> bool {
        !matches!(self.row.kind, RowKind::Session(_)) && self.label == text
    }
}

fn place_of(chat: NodeId, rows: &[SuggestRow]) -> Option<usize> {
    rows.iter().position(|r| r.chat == Some(chat))
}

fn suggest_row(s: &Shown) -> SuggestRow {
    SuggestRow {
        chat: None,
        label: s.label.clone().into(),
        matched: s.matched.clone(),
        note: (!s.row.note.is_empty()).then(|| s.row.note.clone().into()),
        kind: match (s.row.kind, s.row.short()) {
            (RowKind::TerminalOnly, _) => SuggestKind::Dimmed,
            (_, Some(short)) => SuggestKind::Short {
                name: format!("/{short}").into(),
                typed: s.by_short,
            },
            _ => SuggestKind::Choice,
        },
    }
}

fn files_cut_row() -> SuggestRow {
    SuggestRow {
        chat: None,
        label: FILES_CUT.into(),
        matched: 0..0,
        note: None,
        kind: SuggestKind::Note,
    }
}

#[cfg(test)]
mod tests;
