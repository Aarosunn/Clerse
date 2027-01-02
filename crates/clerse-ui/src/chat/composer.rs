use std::collections::HashSet;
use std::time::Duration;

use clerse_protocol::{
    AccountId, AttachmentInput, Call, Driver, FIRST_ACCOUNT, NodeId, PermissionMode,
};
use clerse_theme::components::{ComposerHit, SuggestHit};
use futures::channel::mpsc;
use futures::{SinkExt, StreamExt};
use gpui::{App, ClipboardItem, Context, KeyDownEvent, Window};

use super::attach::{self, DropSays, NotAttached, Refusal, TerminalText};
use super::live::{Live, unix_ms};
use super::mode::{Modes, Runs};
use super::queue::Message;
use super::refused::RefusedDrop;
use super::slash::sessions::{WIPE_OTHERS, bare_wipe, wipe_query};
use super::slash::{self, Native, Outcome, Said};
use crate::app::picker::Own;
use crate::app::ui_state::{AttachRow, Hit, Menu, UiAction, popover_key};
use crate::app::workbench::{BoxAt, Dropped, Source, Workbench};
use crate::canvas::scene::{Body, Composer, WinId};
use crate::chat::window::PillClick;
use crate::derive::{EMPTY_WIN, Lack, lacks};
use crate::state::{Mode, View};

pub const CACHE_RESET_CUE: &str = "Next message re-reads the chat (cache reset)";

pub const BYPASS_OFF_CUE: &str = "Bypass off here: pick it again if you want it";
pub const NO_BYPASS_CUE: &str = "Bypass off: this account has none";

fn mode_in(l: &Live, win: WinId, account: AccountId) -> Option<PermissionMode> {
    match l.daemon_window.get(&win) {
        Some(dw) => {
            let cli = Modes::of(&l.model.accounts, account).driver;
            Some(l.model.mode_on(dw.head, cli))
        }
        None => (win == EMPTY_WIN).then(|| l.model.first_mode()),
    }
}

pub(super) const MAX_SENT_HISTORY: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct SlashRowsKey {
    win: Option<WinId>,
    rev: u64,
    account: AccountId,
    driver: Driver,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SentHistory {
    sent: Vec<String>,
    cursor: Option<usize>,
    draft: String,
    pub(crate) draft_is_picked: bool,
    draft_is_of_erased: bool,
}

impl SentHistory {
    pub fn is_empty(&self) -> bool {
        self.sent.is_empty()
    }

    pub fn is_walking(&self) -> bool {
        self.cursor.is_some()
    }

    pub fn typed(&self, shown: &str) -> String {
        match self.cursor {
            Some(_) if self.draft.trim().is_empty() => shown.to_string(),
            Some(i) if self.sent[i] == shown => self.draft.clone(),
            Some(_) if self.draft_is_picked && bare_wipe(&self.draft) => shown.to_string(),
            Some(_) => Message::in_front(&self.draft, shown),
            None => shown.to_string(),
        }
    }

    pub fn reset(&mut self) {
        self.cursor = None;
        self.draft.clear();
        (self.draft_is_picked, self.draft_is_of_erased) = (false, false);
    }

    pub(crate) fn erases_draft(&mut self) {
        self.draft_is_of_erased = self.is_walking();
    }

    pub(crate) fn drop_erased_draft(&mut self) {
        if std::mem::take(&mut self.draft_is_of_erased) {
            self.draft.clear();
        }
    }

    pub(crate) fn forget(&mut self, gone: &HashSet<String>, in_box: &str) -> Option<String> {
        let goes = |text: &String| gone.contains(text);
        let shown = self.cursor.map(|i| {
            let before = self.sent[..i].iter().filter(|text| !goes(text));
            (goes(&self.sent[i]), before.count())
        });
        let left = match self.cursor {
            Some(i) if self.sent[i] == in_box => self.draft.clone(),
            _ => self.typed(in_box),
        };
        self.sent.retain(|text| !goes(text));
        let (went, at) = shown?;
        self.cursor = Some(at);
        went.then(|| {
            self.reset();
            left
        })
    }

    pub fn push(&mut self, text: impl Into<String>) {
        let t = text.into();
        let trimmed = t.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.sent.last().map(String::as_str) != Some(trimmed) {
            self.sent.push(trimmed.to_string());
            if self.sent.len() > MAX_SENT_HISTORY {
                let drop = self.sent.len() - MAX_SENT_HISTORY;
                self.sent.drain(..drop);
                self.cursor = self.cursor.map(|i| i.saturating_sub(drop));
            }
        }
    }

    pub fn up(&mut self, current: &str) -> Option<&str> {
        if self.sent.is_empty() {
            return None;
        }
        let next = match self.cursor {
            None => {
                self.draft = current.to_string();
                self.sent.len() - 1
            }
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.cursor = Some(next);
        Some(&self.sent[next])
    }

    pub fn down(&mut self) -> Option<&str> {
        let i = self.cursor?;
        if i + 1 < self.sent.len() {
            self.cursor = Some(i + 1);
            Some(&self.sent[i + 1])
        } else {
            self.cursor = None;
            Some(&self.draft)
        }
    }
}

const FILES_PAUSE_MS: u64 = 80;

impl Workbench {
    pub(crate) fn composer_hit(
        &mut self,
        h: ComposerHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if h == ComposerHit::Stop {
            self.model_key("ctrl-c", false, window, cx);
            return;
        }
        if let ComposerHit::Suggest(at) = h {
            return self.slash_pick(at, window, cx);
        }
        if let ComposerHit::Chip(i) = h {
            self.with_live(window, cx, |l| l.model.remove_attachment(i));
            return;
        }
        if let ComposerHit::OpenChip(i) = h {
            return self.open_chip(i, window, cx);
        }
        if h == ComposerHit::PressChips {
            return self.press_chips(window, cx);
        }
        if matches!(h, ComposerHit::QueueEdit | ComposerHit::QueueClear) {
            if let Some(win) = self.composer_win {
                match h == ComposerHit::QueueEdit {
                    true => self.queue_edit(win, window, cx),
                    false => self.queue_clear(win, window, cx),
                }
            }
            return;
        }
        if h == ComposerHit::SendAnyway {
            self.with_live(window, cx, |l| {
                l.model.elsewhere.send_anyway();
                l.dirty = true;
            });
            if self.input.read(cx).text().trim().is_empty() {
                return;
            }
        }
        let Some(h) = super::items::hit(h) else {
            let text = self.input.read(cx).text().to_string();
            match self.slash_takes("enter", &text) {
                Some(o) => self.slash_outcome(o, window, cx),
                None => self
                    .input
                    .update(cx, super::note_editor::NoteEditor::submit_now),
            }
            return;
        };
        if let Some((win, own)) = self.composer_now() {
            let a = self.controls.hit(h, win, own);
            self.ui_action(a, window, cx);
        }
    }

    pub(crate) fn open_menu(&mut self, m: Menu, window: &mut Window, cx: &mut Context<Self>) {
        let Some((win, own)) = self.composer_now() else {
            return;
        };
        let h = match m {
            Menu::Model => Hit::Model,
            Menu::Attach => Hit::Attach,
            Menu::Context => Hit::Context,
            Menu::Folders | Menu::Later | Menu::Copies => {
                return self.ui_action(UiAction::Toggle(m, win), window, cx);
            }
        };
        let a = self.controls.hit(h, win, own);
        self.ui_action(a, window, cx);
        if self.controls.open == Some((Menu::Attach, win)) {
            self.ui_action(UiAction::Move(1), window, cx);
        }
    }

    fn say_send_first(&mut self, cx: &mut Context<Self>) {
        self.slash.say(slash::SEND_FIRST.into());
        self.sync(cx);
    }

    fn slash_rows_key(&self) -> SlashRowsKey {
        let account = self.composer_win.map_or(FIRST_ACCOUNT, |w| self.runs_on(w));
        let (rev, driver) = self.live_ref().map_or((0, Driver::Claude), |l| {
            (l.model.commands_rev(), l.model.cli_of(account).0)
        });
        SlashRowsKey {
            win: self.composer_win,
            rev,
            account,
            driver,
        }
    }

    fn ensure_slash_rows(&mut self) -> (u64, std::sync::Arc<[slash::Row]>) {
        let key = self.slash_rows_key();
        if let Some(cached) = &self.slash_rows_cache
            && cached.key == key
        {
            return (cached.rev, cached.rows.clone());
        }
        let (commands, who) = match (self.composer_win, self.live_ref()) {
            (Some(win), Some(l)) => (
                l.model.slash_commands(win as NodeId, key.account),
                l.model.cli_of(key.account).1,
            ),
            _ => (&[][..], "Claude"),
        };
        let commands = match (commands.is_empty(), key.driver) {
            (true, Driver::Claude) => &slash::BEFORE_ANY_PROCESS[..],
            _ => commands,
        };
        let rows: std::sync::Arc<[slash::Row]> =
            slash::slash_rows(commands, key.driver, who).into();
        let rev = self
            .slash_rows_cache
            .as_ref()
            .map_or(1, |c| c.rev.wrapping_add(1));
        self.slash_rows_cache = Some(crate::app::workbench::SlashRowsCache {
            key,
            rev,
            rows: rows.clone(),
        });
        (rev, rows)
    }

    fn slash_sees_box(&mut self, cx: &App) {
        let input = self.input.read(cx);
        let (text, caret) = (input.text().to_string(), input.caret());
        let (rev, rows) = self.ensure_slash_rows();
        if wipe_query(&text).is_some() {
            self.slash_knows_chats();
        }
        self.slash.update(&text, caret, &rows, rev);
    }

    fn slash_knows_chats(&mut self) {
        let Some(l) = self.live_ref() else { return };
        let line = self.composer_win.filter(|win| *win != EMPTY_WIN);
        let typed_in = line.map(|line| [line, l.win_of_line(line)].map(|w| w as NodeId));
        let others = l
            .model
            .other_chats(typed_in.as_ref().map_or(&[], |all| &all[..]));
        let was_lit = self.slash.lit_chat().is_some();
        self.slash.know_others(others, unix_ms());
        let lit_is_gone = was_lit && self.slash.lit_chat().is_none();
        if lit_is_gone && let Some(win) = self.composer_win {
            self.wipe_picked.insert(win);
        }
    }

    fn slash_takes(&mut self, key: &str, text: &str) -> Option<Outcome> {
        let (_, rows) = self.ensure_slash_rows();
        if let Some(words) = wipe_query(text) {
            self.slash_knows_chats();
            let picked = (self.composer_win).is_some_and(|win| self.wipe_picked.contains(&win));
            if key == "enter" && picked && words.is_empty() && self.slash.lit_chat().is_none() {
                return Some(Outcome::Handled);
            }
        }
        self.slash.key(key, text, &rows)
    }

    pub(crate) fn slash_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.slash.version();
        if let Some(win) = self.composer_win
            && self.has_message_box(win)
            && wipe_query(self.input.read(cx).text()).is_none()
        {
            self.wipe_picked.remove(&win);
        }
        let focused = self.input.read(cx).focus.is_focused(window);
        if !focused || self.composer_now().is_none() {
            self.slash.blur();
        } else {
            self.slash_sees_box(cx);
        }
        self.ask_files_soon(cx);
        self.ask_sessions();
        if self.slash.kind() == Some(slash::Kind::Slash)
            && let Some(win) = self.composer_win
        {
            let account = self.runs_on(win);
            if let Some(l) = self.live_mut()
                && let Some(ask) = l.model.commands_request(win as NodeId, account)
            {
                l.send_all(vec![ask]);
            }
        }
        if self.slash.version() != before {
            self.sync(cx);
        }
    }

    pub fn show_slash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_composer(window, cx);
        self.input.update(cx, |i, cx| {
            i.fill("/".into());
            cx.notify();
        });
    }

    pub fn show_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_composer(window, cx);
        self.input.update(cx, |i, cx| {
            i.fill("Refactor the parser so it\nstreams its tokens instead of\nbuffering the whole file first.".into());
            cx.notify();
        });
    }

    pub fn show_plus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_composer(window, cx);
        self.open_menu(Menu::Attach, window, cx);
    }

    pub fn show_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_composer(window, cx);
        self.open_menu(Menu::Model, window, cx);
        let second = clerse_theme::components::PickAt::Account(1);
        self.ui_action(UiAction::PickRow(second), window, cx);
    }

    pub fn show_mention(
        &mut self,
        files: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_composer(window, cx);
        self.input.update(cx, |i, cx| {
            i.fill("@".into());
            cx.notify();
        });
        cx.defer_in(window, move |t, w, cx| {
            t.slash_update(w, cx);
            let files = clerse_protocol::ProjectFiles {
                files,
                ..Default::default()
            };
            t.slash.offer_files("", files);
            t.sync(cx);
        });
    }

    pub(crate) fn slash_refresh(&mut self) {
        if self.slash.kind() == Some(slash::Kind::Slash) {
            let key = self.slash_rows_key();
            let stale = self.slash_rows_cache.as_ref().is_none_or(|c| c.key != key);
            if stale {
                let (rev, rows) = self.ensure_slash_rows();
                self.slash.refresh(&rows, rev);
            }
        }
        if let Some((q, answer)) = self.live_mut().and_then(|l| l.model.take_files_answer()) {
            self.slash.offer_files(&q, answer);
        }
        if let Some(list) = self.live_mut().and_then(|l| l.model.take_sessions()) {
            self.slash.offer_sessions(list, unix_ms());
        }
        if self.slash.lists_chats() {
            self.slash_knows_chats();
        }
        self.ask_sessions();
    }

    fn ask_sessions(&mut self) {
        if self.slash.wants_sessions()
            && let Some(l) = self.live_mut()
            && let Some(ask) = l.model.sessions_request()
        {
            l.send_all(vec![ask]);
        }
    }

    pub(crate) fn session_words_back(&mut self, cx: &App) {
        let back = (self.live_mut()).is_some_and(|l| l.model.take_session_words_back());
        if back && !self.slash.shows() {
            self.slash_sees_box(cx);
            self.slash.close();
        }
    }

    fn ask_files_soon(&mut self, cx: &mut Context<Self>) {
        let Some(q) = self.slash.wants_files().map(str::to_string) else {
            self.files_timer = None;
            return;
        };
        self.files_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(FILES_PAUSE_MS))
                .await;
            this.update(cx, |t, _| t.ask_files(&q)).ok();
        }));
    }

    fn ask_files(&mut self, q: &str) {
        let chat = self.composer_win.map(|win| win as NodeId);
        if self.slash.take_ask(q)
            && let Some(l) = self.live_mut()
            && let Some(ask) = l.model.files_request(q, chat)
        {
            l.send_all(vec![ask]);
        }
    }

    pub(crate) fn slash_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = {
            let input = self.input.read(cx);
            if !input.focus.is_focused(window) || self.composer_now().is_none() {
                return;
            }
            input.text().to_string()
        };
        if let Some(o) = self.slash_takes(key, &text) {
            cx.stop_propagation();
            self.slash_outcome(o, window, cx);
        }
    }

    fn slash_pick(&mut self, at: SuggestHit, window: &mut Window, cx: &mut Context<Self>) {
        let o = match at {
            SuggestHit::Row(i) => {
                let text = self.input.read(cx).text().to_string();
                let (_, rows) = self.ensure_slash_rows();
                self.slash.pick(i, &text, &rows)
            }
            SuggestHit::Chat(chat) => self.slash.pick_chat(chat),
            SuggestHit::OverChat(chat) => {
                self.slash.light_chat(chat);
                Outcome::Handled
            }
        };
        self.slash_outcome(o, window, cx);
    }

    fn slash_outcome(&mut self, o: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        match o {
            Outcome::Handled => self.ask_sessions(),
            Outcome::Fill { text, caret } => self.input.update(cx, |i, cx| {
                i.fill_at(text, caret);
                cx.notify();
            }),
            Outcome::OpenSession {
                account_id,
                session_id,
                typed,
                rest,
            } => {
                let open = |l: &mut Live| l.model.open_session(account_id, session_id, typed);
                if let Some(calls) = self.live_mut().and_then(open) {
                    self.input.update(cx, |i, cx| {
                        i.fill_at(rest, 0);
                        cx.notify();
                    });
                    self.with_live(window, cx, |l| l.send_all(calls));
                }
            }
            Outcome::WipeOthers(chats) => self.wipe_others(&chats, window, cx),
            Outcome::Native(Native::Clear | Native::Terminal)
                if matches!(self.composer_now(), Some((EMPTY_WIN, _))) =>
            {
                self.say_send_first(cx);
            }
            Outcome::Native(Native::Wipe | Native::WipeNow) if self.writes_to_empty_chat() => {
                self.say_send_first(cx);
            }
            Outcome::Native(Native::RemoteControl) if !self.has_remote_popup() => {
                self.say_send_first(cx);
            }
            Outcome::Native(n) => {
                self.input.update(cx, |i, cx| {
                    i.fill(String::new());
                    cx.notify();
                });
                self.slash_native(n, window, cx);
            }
        }
        self.sync(cx);
    }

    fn wipe_others(&mut self, chats: &[NodeId], window: &mut Window, cx: &mut Context<Self>) {
        if !self.live_ref().is_some_and(|l| l.model.connected) {
            return self.slash.say("not connected".into());
        }
        self.slash.light_none();
        self.keep_now(cx);
        let asker = self.composer_win;
        self.with_live(window, cx, |l| {
            let calls = l.model.wipe_others(asker, chats);
            l.send_all(calls);
        });
        self.input.update(cx, |i, cx| {
            i.fill(WIPE_OTHERS.into());
            cx.notify();
        });
        self.wipe_picked.extend(asker);
        self.slash_sees_box(cx);
    }

    pub(crate) fn say_others_refused(&mut self, cx: &mut Context<Self>) {
        let refused = self.live_mut().map(|l| l.model.take_others_refused());
        for r in refused.unwrap_or_default() {
            if r.asker.is_some() && r.asker == self.composer_win {
                self.slash_sees_box(cx);
                self.slash.say_refused(r.said);
            } else if let Some(l) = self.live_mut() {
                l.model.notice(r.in_status);
            }
        }
    }

    pub(crate) fn say_clear_refused(&mut self, cx: &mut Context<Self>) {
        let refused = self.live_mut().and_then(|l| {
            let clear = l.model.take_clear_busy();
            clear.or_else(|| l.model.take_wipe_refused())
        });
        let Some((node, said)) = refused else { return };
        self.take_returned(cx);
        self.say_above_box_of(node, said, cx);
        self.sync(cx);
    }

    pub(crate) fn unsay_ended(&mut self, cx: &mut Context<Self>) {
        let Source::Live(l) = &self.source else {
            return;
        };
        let before = self.slash.version();
        (self.slash).unsay_ended(|chat, work| l.model.still_works(chat, work));
        if self.slash.version() != before {
            self.sync(cx);
        }
    }

    fn say_above_box_of(&mut self, node: NodeId, said: Said, cx: &mut Context<Self>) {
        let line = self.live_ref().and_then(|l| l.model.own_line(node));
        if line.is_some_and(|l| self.composer_win == Some(l.head as WinId)) {
            self.slash_sees_box(cx);
            self.slash.say_refused(vec![said]);
        }
    }

    pub(crate) fn copy_session_lines(&mut self, cx: &mut Context<Self>) {
        let answers = self.live_mut().map(|l| l.model.take_session_lines());
        for (node, answer) in answers.into_iter().flatten() {
            let words = match answer {
                Ok(line) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(line));
                    slash::COPIED.into()
                }
                Err(why) => why,
            };
            self.say_above_box_of(node, words.into(), cx);
            self.sync(cx);
        }
    }

    pub(crate) fn close_after_clear(&mut self, cx: &mut Context<Self>) {
        let cleared = self.live_mut().map(|l| l.model.take_cleared());
        for head in cleared.unwrap_or_default() {
            let win = head as WinId;
            let popup = self.left_popup_owner() == Some(win);
            let Some(l) = self.live_mut() else { return };
            l.dirty = true;
            if popup {
                l.model.close_left_popup();
            }
            self.forget_sides(head);
            cx.notify();
        }
    }

    fn writes_to_empty_chat(&self) -> bool {
        (self.live_ref().zip(self.composer_now())).is_some_and(|(l, (line, _))| {
            line == EMPTY_WIN || l.model.is_empty_chat(l.win_of_line(line) as NodeId)
        })
    }

    fn has_remote_popup(&self) -> bool {
        (self.live_ref().zip(self.composer_now()))
            .is_some_and(|(l, (line, _))| self.remote_win(l.win_of_line(line)).is_some())
    }

    fn slash_native(&mut self, n: Native, window: &mut Window, cx: &mut Context<Self>) {
        match n {
            Native::Clear => {
                if let Some((win, _)) = self.composer_now() {
                    self.with_live(window, cx, |l| {
                        let win = l.win_of_line(win) as clerse_protocol::NodeId;
                        if let Some(own) = l.model.own_line(win) {
                            l.send_all(vec![Call::ChatClear { node_id: own.tip }]);
                        }
                    });
                }
            }
            Native::Wipe | Native::WipeNow => {
                if n == Native::WipeNow {
                    self.sent_history(self.composer_win).erases_draft();
                }
                if let Some((line, _)) = self.composer_now() {
                    self.with_live(window, cx, |l| {
                        let now = n == Native::WipeNow;
                        let calls = l.model.wipe(l.win_of_line(line) as NodeId, now);
                        l.send_all(calls);
                    });
                }
            }
            Native::Terminal => {
                if let Some((line, _)) = self.composer_now() {
                    self.with_live(window, cx, |l| {
                        if let Some(own) = l.model.own_line(line as NodeId) {
                            l.send_all(vec![Call::SessionLine { node_id: own.head }]);
                        }
                    });
                }
            }
            Native::RemoteControl => {
                if let Some((line, _)) = self.composer_now() {
                    let win = self.live_ref().map_or(line, |l| l.win_of_line(line));
                    self.leave_box(window, cx);
                    self.open_remote(win, cx);
                }
            }
            Native::Resume => self.input.update(cx, |i, cx| {
                i.fill(slash::sessions::RESUME.into());
                cx.notify();
            }),
            Native::Model => self.open_menu(Menu::Model, window, cx),
            Native::Effort => {
                if let Some((win, own)) = self.composer_now() {
                    let levels = true;
                    self.ui_action(UiAction::TogglePicker { win, own, levels }, window, cx);
                }
            }
            Native::Context => self.open_menu(Menu::Context, window, cx),
            Native::Usage => {
                self.rail(clerse_theme::components::RailAction::Settings, window, cx);
                if let Some(l) = self.live_mut()
                    && l.model.view == View::Menu
                {
                    let usage = Some(crate::hub::model::Section::Usage);
                    crate::hub::live::open_settings(&mut l.model.menu, usage);
                }
            }
        }
    }

    pub(crate) fn runs_on(&self, line: WinId) -> AccountId {
        self.controls.options(line).account_id.unwrap_or_else(|| {
            let win = self.live_ref().map_or(line, |l| l.win_of_line(line));
            self.own(win, "", None).account
        })
    }

    pub(crate) fn modes(&self, win: WinId) -> Option<Modes> {
        let l = self.live_ref()?;
        Some(Modes::of(&l.model.accounts, self.runs_on(l.line_in(win))))
    }

    pub(crate) fn pill_modes(&self, win: WinId, mode: PermissionMode) -> Option<Modes> {
        let (l, mut of) = (self.live_ref()?, self.modes(win)?);
        if let Some(dw) = l.daemon_window.get(&win) {
            of.not_its_bypass = l.model.mode_on(dw.head, of.driver) != mode;
            of.runs = l.model.runs_in(dw.tip).map(|(mode, account)| {
                let its = Modes::of(&l.model.accounts, account);
                Runs {
                    mode,
                    driver: its.driver,
                    asks: its.asks,
                }
            });
        }
        Some(of)
    }

    fn has_bypass(&self, win: WinId) -> bool {
        self.modes(win).is_none_or(|m| m.bypass)
    }

    fn no_images(&self, line: Option<WinId>) -> Option<String> {
        let accounts = &self.live_ref()?.model.accounts;
        lacks(accounts, self.runs_on(line?), Lack::Images)
    }

    pub(crate) fn step_mode(
        &mut self,
        win: WinId,
        by: &PillClick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bypass = self.has_bypass(win);
        let line = self.live_ref().map_or(win, |l| l.line_in(win));
        let account = self.runs_on(line);
        self.controls.set_bypass_off(line, false);
        self.with_live(window, cx, |l| {
            let Some(mode) = mode_in(l, win, account).and_then(|m| super::mode::next(m, bypass))
            else {
                return;
            };
            let account = (mode == PermissionMode::Bypass).then_some(account);
            match l.daemon_window.get(&win) {
                Some(dw) => {
                    let set = l.model.pick_mode(by, dw.tip, mode, account);
                    l.send_all(set);
                }
                None => {
                    l.model.set_first_mode(by, mode, account);
                    l.dirty = true;
                }
            }
        });
    }

    /// Line `line` moved from account `before` to another. Bypass was picked for one CLI, so a chat
    /// in it goes to Auto before its next turn, unless the new account has the same CLI and Bypass
    /// too (ADR 0023).
    fn leave_bypass(
        &mut self,
        line: WinId,
        before: AccountId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(l) = self.live_ref() else { return };
        let win = l.win_of_line(line);
        let same_cli = l.model.cli_of(self.runs_on(line)).0 == l.model.cli_of(before).0;
        if mode_in(l, win, before) == Some(PermissionMode::Bypass)
            && !(same_cli && self.has_bypass(win))
        {
            self.with_live(window, cx, |l| match l.daemon_window.get(&win) {
                Some(dw) => {
                    let set = l.model.leave_bypass(dw.tip);
                    l.send_all(set);
                }
                None => {
                    l.model.leave_first_bypass();
                    l.dirty = true;
                }
            });
            self.controls.set_bypass_off(line, true);
        }
    }

    pub(crate) fn composer_now(&self) -> Option<(WinId, Own)> {
        let win = self.composer_win?;
        let at = self.live_ref().map_or(win, |l| l.win_of_line(win));
        match &self.scene.windows.iter().find(|w| w.id == at)?.body {
            Body::Thread {
                composer: Composer::Full {
                    model, model_id, ..
                },
                ..
            } => Some((win, self.own(at, model, model_id.as_deref()))),
            _ => None,
        }
    }

    pub(crate) fn own(&self, win: WinId, label: &str, model: Option<&str>) -> Own {
        let account = self.live_ref().and_then(|l| {
            let tip = l.model.index_of(l.daemon_window.get(&win)?.tip)?;
            Some(l.model.nodes[tip].account_id)
        });
        Own {
            account: account.unwrap_or(clerse_protocol::FIRST_ACCOUNT),
            label: label.to_string(),
            model: model.map(Into::into),
        }
    }

    pub(crate) fn can_open_popover(&self) -> bool {
        match self.live_ref() {
            Some(l) => {
                l.model.view != View::Menu
                    && l.model.mode != Mode::AddProject
                    && !l.model.help
                    && l.model.shell_ask.is_none()
            }
            None => true,
        }
    }

    pub fn ui_action(&mut self, a: UiAction, window: &mut Window, cx: &mut Context<Self>) {
        let pick = self.controls.attach_pick(&a);
        let closes = pick.is_some_and(|row| row != AttachRow::FromChats);
        let a = if closes { UiAction::Close } else { a };
        let was_open = self.controls.open.is_some();
        let was_picker = self.controls.picker().is_some();
        if !was_open {
            if matches!(a, UiAction::Toggle(..) | UiAction::TogglePicker { .. })
                && !self.can_open_popover()
            {
                return;
            }
            self.refocus_input = self.input.read(cx).focus.is_focused(window);
        }
        let before =
            (self.controls.picking()).map(|(w, own)| (w, own.clone(), self.controls.now(w, own)));
        self.controls.apply(a);
        if let Some((w, own, before)) = before {
            let now = self.controls.now(w, &own);
            if now != before {
                let newest = (self.live_ref()).and_then(|l| l.model.newest_before(w as NodeId));
                self.controls.picked(w, newest);
                self.keep_now(cx);
            }
            if now.account != before.account {
                self.leave_bypass(w, before.account, window, cx);
            }
        }
        let open = self.controls.open.is_some();
        if self.controls.picker().is_some() && !was_picker {
            self.with_live(window, cx, |l| {
                let asks = l.model.ask_models();
                l.send_all(asks);
            });
        }
        if open && !was_open {
            window.focus(&self.focus, cx);
        } else if !open && was_open && self.refocus_input {
            window.focus(&self.input.read(cx).focus.clone(), cx);
        }
        self.sync(cx);
        if let Some(row) = pick {
            self.attach_row(row, window, cx);
        }
    }

    pub(crate) fn attach_row(
        &mut self,
        row: AttachRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            AttachRow::File => self.pick_attachments(false, window, cx),
            AttachRow::Image => match self.no_images(self.composer_win) {
                Some(why) => self.attach_at_once(Err(Refusal::NoImages(why).into()), window, cx),
                None => self.pick_attachments(true, window, cx),
            },
            AttachRow::Note => {
                let head = self.live_ref().and_then(|l| {
                    let sel = l.model.selected?;
                    l.win_of_node.get(&sel).map(|&w| w as NodeId)
                });
                self.add_view(window, cx, move |m, node| {
                    crate::viewer::linked_note_view(m, node, head)
                });
            }
            AttachRow::SideQuestion => self.open_btw(window, cx),
            AttachRow::FromChats => self.switch_receiving(window, cx),
        }
    }

    fn pick_attachments(&mut self, images_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.files_asked();
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: images_only.then(|| "Add an image".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = rx.await;
            this.update_in(cx, |t, w, cx| {
                let to = t.files_come(to);
                match picked {
                    Ok(Ok(Some(paths))) => t.attach_for(to, &paths, images_only, w, cx),
                    Ok(Err(e)) => t.attach_note(format!("file picker: {e}"), w, cx),
                    _ => {}
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn attach_note(&mut self, msg: String, window: &mut Window, cx: &mut Context<Self>) {
        self.with_live(window, cx, |l| l.model.set_error(msg));
    }

    pub fn attach_paths(
        &mut self,
        paths: &[std::path::PathBuf],
        images_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.attach_for(self.box_now(), paths, images_only, window, cx);
    }

    pub(crate) fn attach_for(
        &mut self,
        to: BoxAt,
        paths: &[std::path::PathBuf],
        images_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let elsewhere = to.project.filter(|_| to.project != self.workspace);
        let no_images = match to.line.zip(elsewhere) {
            Some((line, project)) => {
                let picks = self.left.get(&project).map(|l| l.picks.options(line));
                let account = picks.and_then(|o| o.account_id).unwrap_or(FIRST_ACCOUNT);
                (self.live_ref()).and_then(|l| lacks(&l.model.accounts, account, Lack::Images))
            }
            None => self.no_images(to.line),
        };
        let paths = paths.to_vec();
        let (mut read, files) = mpsc::channel(0);
        cx.background_executor()
            .spawn(async move {
                for path in paths {
                    let file = attach::read_for_message(&path, images_only, no_images.as_deref());
                    if read.send(file).await.is_err() {
                        return;
                    }
                }
            })
            .detach();
        let nth = self.newer_drop();
        let begun = self.read_begins(to, Dropped { nth, files });
        self.with_live(window, cx, |l| l.model.status.clear());
        let Some(reading) = begun else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            while let Some(mut dropped) = reading.next_drop() {
                let mut missed = vec![];
                while let Some(file) = dropped.files.next().await {
                    let done = this.update_in(cx, |t, w, cx| match t.still_reads(&reading) {
                        true => t.attach_read(reading.to(), file, w, cx),
                        false => Ok(()),
                    })?;
                    missed.extend(done.err());
                }
                this.update_in(cx, |t, w, cx| {
                    t.say_missed(dropped.nth, reading.to(), missed, w, cx);
                })?;
            }
            this.update(cx, |t, _| t.read_ends(&reading))
        })
        .detach();
    }

    fn newer_drop(&mut self) -> u64 {
        self.refused_drop = None;
        self.newest_drop += 1;
        self.newest_drop
    }

    fn attach_read(
        &mut self,
        to: BoxAt,
        file: Result<AttachmentInput, NotAttached>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), NotAttached> {
        self.attach_with(attach::add, to, file?, window, cx)
    }

    fn attach_with(
        &mut self,
        add: fn(&mut Vec<AttachmentInput>, AttachmentInput) -> Result<bool, Refusal>,
        to: BoxAt,
        file: AttachmentInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), NotAttached> {
        let name = file.name.clone();
        let Some(files) = self.files_at(to) else {
            return Ok(());
        };
        let new = add(files, file)?;
        self.kept.changed = true;
        self.with_live(window, cx, |l| {
            if !new {
                l.model.say_already_attached(&name);
            }
        });
        Ok(())
    }

    fn say_missed(
        &mut self,
        nth: u64,
        at: BoxAt,
        missed: Vec<NotAttached>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match DropSays::of(missed) {
            Some(DropSays::Failure(why)) => self.attach_note(why, window, cx),
            Some(DropSays::Refused { words, key }) if nth == self.newest_drop => {
                self.refused_drop = Some(RefusedDrop::new(at, words, key));
                self.sync(cx);
            }
            Some(DropSays::Refused { .. }) | None => {}
        }
    }

    fn attach_at_once(
        &mut self,
        file: Result<AttachmentInput, NotAttached>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (nth, at) = (self.newer_drop(), self.box_now());
        self.with_live(window, cx, |l| l.model.status.clear());
        let missed = self.attach_read(at, file, window, cx).err();
        self.say_missed(nth, at, Vec::from_iter(missed), window, cx);
    }

    pub fn attach_text(
        &mut self,
        chat: WinId,
        text: TerminalText,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let own = (self.live_ref())
            .and_then(|l| Some(l.model.own_line(chat as NodeId)?.head as WinId))
            .or((chat == EMPTY_WIN).then_some(EMPTY_WIN));
        let Some(line) = own else {
            return self.attach_note("This chat is no longer there".into(), window, cx);
        };
        let to = BoxAt {
            line: Some(line),
            project: self.workspace,
        };
        let nth = self.newer_drop();
        self.with_live(window, cx, |l| l.model.status.clear());
        let file = text.into_input().map_err(NotAttached::from);
        let done = file.and_then(|file| self.attach_with(attach::add_text, to, file, window, cx));
        if let Err(why) = done {
            return self.say_missed(nth, self.box_now(), vec![why], window, cx);
        }
        self.show_box(line, window, cx);
    }

    fn show_box(&mut self, line: WinId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        l.ui.reveal(&l.docks, line as NodeId);
        l.dirty = true;
        self.refresh(cx);
        let win = self.live_ref().map_or(line, |l| l.win_of_line(line));
        self.type_in(win, window, cx);
    }

    pub(crate) fn paste_attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = cx.read_from_clipboard();
        let files = held.as_ref().and_then(super::note_editor::copied_files);
        if let Some(files) = files {
            return self.attach_paths(files, false, window, cx);
        }
        if let Some(why) = self.no_images(self.composer_win) {
            return self.attach_at_once(Err(Refusal::NoImages(why).into()), window, cx);
        }
        let img = held.and_then(|c| {
            c.entries().iter().find_map(|e| match e {
                gpui::ClipboardEntry::Image(i) => Some(i.clone()),
                _ => None,
            })
        });
        let Some(img) = img else {
            return self.attach_note("no image on the clipboard".into(), window, cx);
        };
        let (ext, mt) = match img.format {
            gpui::ImageFormat::Png => ("png", "image/png"),
            gpui::ImageFormat::Jpeg => ("jpg", "image/jpeg"),
            gpui::ImageFormat::Webp => ("webp", "image/webp"),
            gpui::ImageFormat::Gif => ("gif", "image/gif"),
            _ => {
                return self.attach_note("clipboard image format not supported".into(), window, cx);
            }
        };
        let name = format!("pasted.{ext}");
        let picture = attach::image_input(&name, mt, &img.bytes);
        self.attach_at_once(picture.map_err(NotAttached::from), window, cx);
    }

    pub(crate) fn popover_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        match crate::chat::live::key_name(&e.keystroke).as_deref() {
            Some("escape") if self.escapes_later_edit(window, cx) => {}
            Some("ctrl-m") => self.open_menu(Menu::Model, window, cx),
            Some("ctrl-u") => self.open_menu(Menu::Attach, window, cx),
            Some("ctrl-g") => self.open_menu(Menu::Context, window, cx),
            Some(k) => {
                if let Some(a) = popover_key(k) {
                    self.ui_action(a, window, cx);
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    #[test]
    fn sent_history_walks_up_and_down_and_restores_draft() {
        let mut h = SentHistory::default();
        h.push("first");
        h.push("second");
        assert_eq!(h.up("draft"), Some("second"));
        assert_eq!(h.up("draft"), Some("first"));
        assert_eq!(h.up("draft"), Some("first"));
        assert_eq!(h.down(), Some("second"));
        assert_eq!(h.down(), Some("draft"));
        assert_eq!(h.down(), None);
    }

    #[test]
    fn what_is_typed_outlives_a_walk_through_the_history() {
        let mut h = SentHistory::default();
        assert_eq!(h.typed("abc"), "abc");
        h.push("first");
        h.up("");
        assert_eq!(h.typed("first"), "first", "nothing else was typed");
        h.reset();
        h.up("abc");
        assert_eq!(h.typed("first"), "abc");
        assert_eq!(h.typed("first, changed"), "abc\n\nfirst, changed");
        h.down();
        assert_eq!(h.typed("abc, more"), "abc, more");
        h.up("abc");
        for i in 0..MAX_SENT_HISTORY {
            h.push(format!("msg-{i}"));
        }
        assert_eq!(h.typed("msg-0"), "abc", "the walk goes on at the oldest");
    }

    #[test]
    fn cache_reset_cue_matches_ux_copy() {
        assert_eq!(
            CACHE_RESET_CUE,
            "Next message re-reads the chat (cache reset)"
        );
    }

    #[test]
    fn sent_history_drops_oldest_entries_past_cap() {
        let mut h = SentHistory::default();
        for i in 0..(MAX_SENT_HISTORY + 50) {
            h.push(format!("msg-{i}"));
        }
        assert_eq!(h.sent.len(), MAX_SENT_HISTORY);
        assert_eq!(h.sent.first().map(String::as_str), Some("msg-50"));
        assert_eq!(
            h.sent.last().map(String::as_str),
            Some(format!("msg-{}", MAX_SENT_HISTORY + 49).as_str())
        );
    }
}
