//! The composer's buttons and popovers, attach rows and paste.

use std::time::Duration;

use clerse_protocol::{AccountId, Call, Driver, FIRST_ACCOUNT, NodeId, PermissionMode};
use clerse_theme::components::ComposerHit;
use gpui::{Context, KeyDownEvent, Window};

use super::live::Live;
use super::mode::{Modes, Runs};
use super::slash::{self, Native, Outcome};
use crate::app::picker::Own;
use crate::app::ui_state::{AttachRow, Hit, Menu, UiAction, popover_key};
use crate::app::workbench::Workbench;
use crate::canvas::scene::{Body, Composer, WinId};
use crate::chat::window::PillClick;
use crate::derive::{EMPTY_WIN, Lack, lacks};
use crate::state::{Mode, View};

/// Shown in the composer after a model change until the next send (M63, artifact `#demo-cue`).
pub const CACHE_RESET_CUE: &str = "Next message re-reads the chat (cache reset)";

/// Shown in the composer from the pick of an account of another CLI until the next send, when the
/// chat was in Bypass: that was picked for the CLI before (ADR 0023).
pub const BYPASS_OFF_CUE: &str = "Bypass off here: pick it again if you want it";
/// The same with an account that has no Bypass to pick.
pub const NO_BYPASS_CUE: &str = "Bypass off: this account has none";

/// The permission mode the pill of window `win` shows with `account` picked there: its chat's, or in
/// an empty project the one its first chat will get.
fn mode_in(l: &Live, win: WinId, account: AccountId) -> Option<PermissionMode> {
    match l.daemon_window.get(&win) {
        Some(dw) => {
            let cli = Modes::of(&l.model.accounts, account).driver;
            Some(l.model.mode_on(dw.head, cli))
        }
        None => (win == EMPTY_WIN).then(|| l.model.first_mode()),
    }
}

/// Maximum prompts kept in a chat's Up/Down [`SentHistory`] (matches `NoteBuffer::HISTORY`).
pub const MAX_SENT_HISTORY: usize = 200;

/// What the `/` list of a composer is made from: while this is the same, so are its rows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct SlashRowsKey {
    win: Option<WinId>,
    /// `Model::commands_rev`.
    rev: u64,
    /// Whose commands: the account the next turn runs on, and its CLI.
    account: AccountId,
    driver: Driver,
}

/// Per-chat sent message history walked with Up / Down (M68). Pure: restores the unsent draft
/// when walking back down past the newest sent message.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SentHistory {
    sent: Vec<String>,
    /// Index into `sent` while walking history; `None` when on the live draft.
    cursor: Option<usize>,
    /// Draft saved when Up first entered history.
    draft: String,
}

impl SentHistory {
    pub fn is_empty(&self) -> bool {
        self.sent.is_empty()
    }

    pub fn is_walking(&self) -> bool {
        self.cursor.is_some()
    }

    pub fn reset(&mut self) {
        self.cursor = None;
        self.draft.clear();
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
            }
        }
        self.cursor = None;
        self.draft.clear();
    }

    /// Move to an older sent message, saving `current` as the draft on first press.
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

    /// Move toward newer sent messages, restoring the saved draft at the end.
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

/// How long typing in an `@word` pauses before its files are asked for.
const FILES_PAUSE_MS: u64 = 80;

impl Workbench {
    /// A full-composer click on the canvas: send is Enter; the rest is UI-only.
    pub(crate) fn composer_hit(
        &mut self,
        h: ComposerHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if h == ComposerHit::Stop {
            // The stop square is ctrl-c: the same key, the same `turn.cancel`.
            self.model_key("ctrl-c", false, window, cx);
            return;
        }
        if let ComposerHit::Suggest(i) = h {
            return self.slash_pick(i, window, cx);
        }
        if let ComposerHit::Chip(i) = h {
            self.with_live(window, cx, |l| l.model.remove_attachment(i));
            return;
        }
        if matches!(h, ComposerHit::QueueEdit | ComposerHit::QueueClear) {
            if let Some(win) = self.composer_win {
                match h == ComposerHit::QueueEdit {
                    true => self.queue_edit(win, cx),
                    false => self.queue_clear(win, window, cx),
                }
            }
            return;
        }
        let Some(h) = super::items::hit(h) else {
            // The send button is Enter: a typed `/command` (or the lit `/` row) runs here too.
            let text = self.input.read(cx).text().to_string();
            let (_, rows) = self.ensure_slash_rows();
            match self.slash.key("enter", &text, &rows) {
                Some(o) => self.slash_outcome(o, window, cx),
                None => self.input.update(cx, |i, cx| i.submit_now(cx)),
            }
            return;
        };
        if let Some((win, own)) = self.composer_now() {
            let a = self.controls.hit(h, win, own);
            self.ui_action(a, window, cx);
        }
    }

    /// ctrl-m / ctrl-u: open (or close) a popover on the composer that is showing.
    pub(crate) fn open_menu(&mut self, m: Menu, window: &mut Window, cx: &mut Context<Self>) {
        let Some((win, own)) = self.composer_now() else {
            return;
        };
        let h = match m {
            Menu::Model => Hit::Model,
            Menu::Attach => Hit::Attach,
            Menu::Context => Hit::Context,
        };
        let a = self.controls.hit(h, win, own);
        self.ui_action(a, window, cx);
        if self.controls.open == Some((Menu::Attach, win)) {
            // The keys opened it: they start on its first row.
            self.ui_action(UiAction::Move(1), window, cx);
        }
    }

    /// `/clear` on the empty project's "New chat": there is no window to clear until its first
    /// message makes one.
    fn say_send_first(&mut self, cx: &mut Context<Self>) {
        self.slash.say(slash::SEND_FIRST.into());
        self.sync(cx);
    }

    /// The cache key of the current composer's `/` rows.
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

    /// The `/` list's rows for the chat whose composer is showing (cached per
    /// [`Self::slash_rows_key`] so keystrokes and frames don't rebuild all rows).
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

    /// The composer's input changed (text, caret) or gained or lost the keys: re-filter the `/`
    /// list, or close it when the input has no keys. The first time it opens on a chat, that
    /// chat's commands are asked for.
    pub(crate) fn slash_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.slash.version();
        let (focused, text, caret) = {
            let input = self.input.read(cx);
            let focused = input.focus.is_focused(window);
            if !focused || self.composer_now().is_none() {
                (false, String::new(), 0)
            } else {
                (true, input.text().to_string(), input.caret())
            }
        };
        if !focused {
            self.slash.blur();
        } else {
            let (rev, rows) = self.ensure_slash_rows();
            self.slash.update_cached(&text, caret, &rows, rev);
        }
        self.ask_files_soon(cx);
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

    /// `--fixture canvas-slash`: the composer has the keys and `/` typed, so its list is open.
    pub fn show_slash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_composer(window, cx);
        self.input.update(cx, |i, cx| {
            i.fill("/".into());
            cx.notify();
        });
    }

    /// `--fixture canvas-draft`: the composer has the keys and a three-line draft, so its box is
    /// three rows tall.
    pub fn show_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_composer(window, cx);
        self.input.update(cx, |i, cx| {
            i.fill("Refactor the parser so it\nstreams its tokens instead of\nbuffering the whole file first.".into());
            cx.notify();
        });
    }

    /// `--fixture canvas-plus`: the composer's `+` menu open.
    pub fn show_plus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_composer(window, cx);
        self.open_menu(Menu::Attach, window, cx);
    }

    /// `--fixture picker-accounts`: the model picker open, its second account shown.
    pub fn show_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_composer(window, cx);
        self.open_menu(Menu::Model, window, cx);
        let second = clerse_theme::components::PickAt::Account(1);
        self.ui_action(UiAction::PickRow(second), window, cx);
    }

    /// `--fixture canvas-mention`: the composer has the keys and `@` typed, and the daemon's
    /// answer (`files`) is in, so its list is open.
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
        // After the input's own change has been looked at (it needs the keys, which the focus
        // gives at the next turn of the loop).
        cx.defer_in(window, move |t, w, cx| {
            t.slash_update(w, cx);
            t.slash.offer_files("", files);
            t.sync(cx);
        });
    }

    /// The chat's commands may have changed: an open `/` list re-filters with them. The daemon's
    /// files for an `@word` may have come: the list takes them if they are still for what is typed.
    pub(crate) fn slash_refresh(&mut self) {
        if self.slash.kind() == Some(slash::Kind::Slash) {
            let key = self.slash_rows_key();
            let stale = self.slash_rows_cache.as_ref().is_none_or(|c| c.key != key);
            if stale {
                let (rev, rows) = self.ensure_slash_rows();
                self.slash.refresh_cached(&rows, rev);
            }
        }
        if let Some((q, files)) = self.live_mut().and_then(|l| l.model.take_files_answer()) {
            self.slash.offer_files(&q, files);
        }
    }

    /// A new `@word` is under the caret: once typing has paused, ask the daemon for its files
    /// (`project.files`). One wait at a time: each change replaces (drops, so cancels) the last.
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
        if self.slash.take_ask(q)
            && let Some(l) = self.live_mut()
            && let Some(ask) = l.model.files_request(q)
        {
            l.send_all(vec![ask]);
        }
    }

    /// A key the `/` list may own (`SlashMenu::key`): taken, it goes no further.
    pub(crate) fn slash_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = {
            let input = self.input.read(cx);
            if !input.focus.is_focused(window) || self.composer_now().is_none() {
                return;
            }
            input.text().to_string()
        };
        let (_, rows) = self.ensure_slash_rows();
        if let Some(o) = self.slash.key(key, &text, &rows) {
            cx.stop_propagation();
            self.slash_outcome(o, window, cx);
        }
    }

    /// A click on row `i` of the `/` list.
    fn slash_pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text().to_string();
        let (_, rows) = self.ensure_slash_rows();
        let o = self.slash.pick(i, &text, &rows);
        self.slash_outcome(o, window, cx);
    }

    fn slash_outcome(&mut self, o: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        match o {
            Outcome::Handled => {}
            Outcome::Fill { text, caret } => self.input.update(cx, |i, cx| {
                i.fill_at(text, caret);
                cx.notify();
            }),
            // `/clear` on an empty project's "New chat": explained, not run, and the
            // text stays, as for a terminal-only command (clearing it would drop the message).
            Outcome::Native(Native::Clear)
                if matches!(self.composer_now(), Some((EMPTY_WIN, _))) =>
            {
                self.say_send_first(cx)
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

    /// A `chat.clear` the daemon refused (`busy`): the list box says why where it explains a
    /// terminal-only command. Nothing was cleared.
    pub(crate) fn say_clear_refused(&mut self, cx: &mut Context<Self>) {
        if self.live_mut().is_some_and(|l| l.model.take_clear_busy()) {
            self.slash.say(slash::CLEAR_BUSY.into());
            self.sync(cx);
        }
    }

    /// What hung from a window that was just cleared closes: its open left list, its side question,
    /// the windows of its agents and shells. Another window's stay, and so do all Views.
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

    /// A Clerse shortcut typed or picked in the `/` list (the artifact's `SLASH_NATIVE`).
    fn slash_native(&mut self, n: Native, window: &mut Window, cx: &mut Context<Self>) {
        match n {
            // Nothing changes here: the divider shows when the daemon's `chat_cleared` arrives, a
            // refusal (a turn is running) when its answer does (`say_clear_refused`).
            // It clears the window's own chain, also while a branch stands in place at one of its
            // counters. The chain is named by its tip: the daemon resolves the window (a shown
            // retry or an old branch inside it is its own).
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
            Native::Model => self.open_menu(Menu::Model, window, cx),
            Native::Effort => {
                if let Some((win, own)) = self.composer_now() {
                    // The picker with the cursor on the chat's level.
                    let levels = true;
                    self.ui_action(UiAction::TogglePicker { win, own, levels }, window, cx);
                }
            }
            Native::Context => self.open_menu(Menu::Context, window, cx),
            Native::Usage => {
                // Settings over the canvas, as the rail opens it, on its Usage page.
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

    /// The account the next turn of line `line` runs on: the picked one, else its last message's.
    fn runs_on(&self, line: WinId) -> AccountId {
        self.controls.options(line).account_id.unwrap_or_else(|| {
            let win = self.live_ref().map_or(line, |l| l.win_of_line(line));
            self.own(win, "").account
        })
    }

    /// The CLI that window `win`'s next turn runs on, and its permission modes; `None` without a daemon.
    pub(crate) fn modes(&self, win: WinId) -> Option<Modes> {
        let l = self.live_ref()?;
        Some(Modes::of(&l.model.accounts, self.runs_on(l.line_in(win))))
    }

    /// [`Self::modes`] with what the pill of `win`, a chat in `mode`, shows besides.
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

    /// Why the next message of `line` takes no image. `None`: it does.
    fn no_images(&self, line: Option<WinId>) -> Option<String> {
        let accounts = &self.live_ref()?.model.accounts;
        lacks(accounts, self.runs_on(line?), Lack::Images)
    }

    /// The user clicked the pill: ask the daemon for the mode after the stored one of window `win`'s
    /// daemon window (`chat.set_mode`, named by the shown chain's tip: the daemon resolves the window).
    /// Nothing changes here: the pill shows the new mode when the daemon's answer and its
    /// `chat_mode_updated` event arrive. An empty project's window has no daemon window yet: its
    /// mode is kept here for the first chat.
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
            // Bypass is for the CLI that is asked next.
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

    /// Line `line` moved from account `before` to another. A chat in Bypass goes to Auto now, before
    /// its next turn, unless that is the same CLI and has Bypass too: it was picked for that CLI.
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
            // Auto by name, never a step from the mode there is: seen from the account that is picked
            // now that is Auto already, and the step after it is Bypass.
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

    /// Whether the window of line `win` has no messages yet (empty chat).
    fn window_is_empty(&self, win: WinId) -> bool {
        let win = self.live_ref().map_or(win, |l| l.win_of_line(win));
        match self.scene.windows.iter().find(|w| w.id == win) {
            Some(w) => match &w.body {
                Body::Thread { items, .. } => items.is_empty(),
                _ => true,
            },
            None => true,
        }
    }

    /// The full composer on screen: its line, and what that runs on while nothing was picked.
    pub(crate) fn composer_now(&self) -> Option<(WinId, Own)> {
        let win = self.composer_win?;
        let at = self.live_ref().map_or(win, |l| l.win_of_line(win));
        match &self.scene.windows.iter().find(|w| w.id == at)?.body {
            Body::Thread {
                composer: Composer::Full { model, .. },
                ..
            } => Some((win, self.own(at, model))),
            _ => None,
        }
    }

    /// What the line shown in window `win` runs on while nothing was picked: the account of its last
    /// message, and `label`, its composer's in the scene.
    pub(crate) fn own(&self, win: WinId, label: &str) -> Own {
        let account = self.live_ref().and_then(|l| {
            let tip = l.model.index_of(l.daemon_window.get(&win)?.tip)?;
            Some(l.model.nodes[tip].account_id)
        });
        Own {
            account: account.unwrap_or(clerse_protocol::FIRST_ACCOUNT),
            label: label.to_string(),
        }
    }

    /// Popovers open on the canvas: never over the menu, a modal field or the key sheet. While a
    /// request waits they do: the open one takes the keys, and none of them reaches the card.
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

    /// The next message of `win` runs on something else than the last one, picked after message
    /// `newest`: its box says so, and it is kept until that message goes out.
    pub(crate) fn pick_for_next(&mut self, win: WinId, newest: Option<NodeId>) {
        self.controls.picked(win, newest);
        if !self.window_is_empty(win) {
            self.controls.set_cache_reset(win, true);
        }
    }

    /// Change the UI-only state; the open popover takes the keys, and on close they go back to
    /// the input if it had them. Sends nothing.
    pub fn ui_action(&mut self, a: UiAction, window: &mut Window, cx: &mut Context<Self>) {
        // An attach row closes the menu, then does its thing.
        let pick = self.controls.attach_pick(&a);
        let a = if pick.is_some() { UiAction::Close } else { a };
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
                self.pick_for_next(w, newest);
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
            window.focus(&self.focus);
        } else if !open && was_open && self.refocus_input {
            window.focus(&self.input.read(cx).focus.clone());
        }
        self.sync(cx);
        if let Some(row) = pick {
            self.attach_row(row, window, cx);
        }
    }

    /// An attach menu row (composer `+`, ctrl-u).
    pub(crate) fn attach_row(
        &mut self,
        row: AttachRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            AttachRow::File => self.pick_attachments(false, window, cx),
            AttachRow::Image => match self.no_images(self.composer_win) {
                Some(why) => self.attach_note(why, window, cx),
                None => self.pick_attachments(true, window, cx),
            },
            // artifact `plus-note`: a new empty note View linked to this chat.
            AttachRow::Note => {
                // Linked to the window it was made in (its head node), as a View's chain links.
                let head = self.live_ref().and_then(|l| {
                    let sel = l.model.selected?;
                    l.win_of_node.get(&sel).map(|&w| w as NodeId)
                });
                self.add_view(window, cx, move |m, node| {
                    crate::viewer::linked_note_view(m, node, head)
                })
            }
            // The btw panel out of the chat's left edge.
            AttachRow::SideQuestion => self.open_btw(window, cx),
        }
    }

    /// Upload a file / Add an image: the system file picker (it has no type filter, so
    /// `images_only` refuses other files after the pick), then a chip for each file.
    fn pick_attachments(&mut self, images_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Another chat can have the text box when the picker closes.
        let asked = self.composer_win;
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: images_only.then(|| "Add an image".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = rx.await;
            this.update_in(cx, |t, w, cx| match picked {
                Ok(Ok(Some(paths))) => t.attach_for(asked, &paths, images_only, w, cx),
                Ok(Err(e)) => t.attach_note(format!("file picker: {e}"), w, cx),
                _ => {} // cancelled
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn attach_note(&mut self, msg: String, window: &mut Window, cx: &mut Context<Self>) {
        self.with_live(window, cx, |l| l.model.set_error(msg));
    }

    /// Files dropped or pasted: as [`Self::attach_for`], for the text box as it is.
    pub fn attach_paths(
        &mut self,
        paths: &[std::path::PathBuf],
        images_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.attach_for(self.composer_win, paths, images_only, window, cx);
    }

    /// Files for line `line`: each becomes a chip in its text box, or in its draft if another line has
    /// the box (or an error on the status line). With `images_only`, anything that is not an image is
    /// refused.
    pub(crate) fn attach_for(
        &mut self,
        line: Option<WinId>,
        paths: &[std::path::PathBuf],
        images_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let away = line.filter(|_| line != self.composer_win);
        // The "New chat" that asked is a chat by now, or another workspace's.
        if away == Some(EMPTY_WIN) {
            let gone = "the files are not attached: the new chat they were for is gone";
            return self.attach_note(gone.into(), window, cx);
        }
        let no_images = self.no_images(line);
        let mut draft = away.map(|w| self.drafts.remove(&w).unwrap_or_default());
        self.with_live(window, cx, |l| {
            // `attach_path` looks at the chips that are there.
            let mut swap = |l: &mut Live| {
                if let Some(d) = &mut draft {
                    std::mem::swap(&mut d.files, &mut l.model.attachments);
                }
            };
            swap(l);
            let mut refused = vec![];
            for p in paths {
                let done = match &no_images {
                    Some(why) if crate::chat::attach::is_image(p) => Err(why.clone()),
                    _ => l.model.attach_path(p, images_only),
                };
                refused.extend(done.err());
            }
            swap(l);
            // Said last: a file that was taken clears the line.
            match &refused[..] {
                [] => {}
                [why] => l.model.set_error(why.clone()),
                [why, more @ ..] => {
                    (l.model).set_error(format!("{why} (and {} more not attached)", more.len()))
                }
            }
        });
        if let Some((line, draft)) = away.zip(draft).filter(|(_, d)| !d.is_empty()) {
            self.return_to_box(line, draft, cx);
            self.kept.changed = true;
        }
    }

    /// ctrl-v: the files on the clipboard, or its image, become chips. Its text the box takes.
    pub(crate) fn paste_attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = cx.read_from_clipboard();
        let files = held.as_ref().and_then(super::note_editor::copied_files);
        if let Some(files) = files {
            return self.attach_paths(files, false, window, cx);
        }
        if let Some(why) = self.no_images(self.composer_win) {
            return self.attach_note(why, window, cx);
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
        match crate::chat::attach::image_input(&name, mt, &img.bytes) {
            Ok(a) => self.with_live(window, cx, |l| l.model.attach(a)),
            Err(e) => self.attach_note(e, window, cx),
        }
    }

    /// A key while a popover is open: only its keys act (j / k, arrows, Enter, Esc, and its own
    /// chord to close it); every other key is swallowed.
    pub(crate) fn popover_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        match crate::chat::live::key_name(&e.keystroke).as_deref() {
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
