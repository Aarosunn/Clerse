//! The one text box: which line has it, and how the user's words get into the right one.
//!
//! `composer_win` says whose text is in it, and follows the selection when the scene is derived. Code
//! that puts words in names the line they are for ([`Workbench::give_words`]): if the box is another's
//! by then, they go to that line's draft. Code that has the user type somewhere else goes through
//! [`Workbench::type_in`], or [`crate::state::Model::go_to_new`] for a window that is not there yet.

use super::*;
use crate::chat::queue::Message;
use crate::state::MODAL_GRACE_MS;
use crate::state::coming::Coming;

impl Workbench {
    /// The user goes on typing in window `win`: it is selected, the text box is its own, and has the
    /// keys. All of it in one step: were the box still another's, the words would go to that chat.
    pub(crate) fn type_in(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        self.win_event(WinEvent::Select(win), window, cx);
        if !self.is_selected(win) {
            return;
        }
        self.leave_coming(cx);
        self.refresh(cx);
        let input = self.input.read(cx).focus.clone();
        window.focus(&input);
        self.adopt_focus(window, cx);
    }

    /// The user does something in the selected window's own box: it has the text box again, if a window
    /// on its way had it.
    pub(crate) fn leave_coming(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && l.model.coming.typing().is_some()
        {
            l.model.coming.leave();
            l.dirty = true;
            self.refresh(cx);
        }
    }

    /// Put `message` in front of whatever is typed for line `win`, its files before the ones there.
    /// The caret stays where it was in what is typed.
    pub(crate) fn return_to_box(&mut self, win: WinId, message: Message, cx: &mut Context<Self>) {
        self.give_words(win, message, None, cx);
    }

    /// The same, with the caret at `caret` in `message`, where the user was typing it.
    pub(crate) fn give_words(
        &mut self,
        win: WinId,
        message: Message,
        caret: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if self.composer_win != Some(win) {
            return self.drafts.entry(win).or_default().push_front(message);
        }
        let Message { text, files } = message;
        self.input.update(cx, |i, cx| {
            let typed = i.text().to_string();
            let all = Message::in_front(&text, &typed);
            let after = typed.len() - i.caret();
            let at = caret.unwrap_or(all.len() - after.min(all.len()));
            i.fill_at(all, at);
            cx.notify();
        });
        if let Some(l) = self.live_mut() {
            l.model.attachments.splice(0..0, files);
        }
    }

    /// The windows that came, or were refused: the words typed for them go there, or back. Before the
    /// derive that first shows them.
    pub(crate) fn settle_coming(&mut self, cx: &mut Context<Self>) {
        let settled = (self.live_mut()).map(|l| std::mem::take(&mut l.model.coming.settled));
        for (c, made) in settled.unwrap_or_default() {
            match made {
                Some(node) => self.new_line_is_there(c, node, cx),
                None => self.new_line_refused(c, cx),
            }
        }
    }

    fn new_line_is_there(&mut self, c: Coming, node: NodeId, cx: &mut Context<Self>) {
        let Some(m) = self.live_ref().map(|l| &l.model) else {
            return;
        };
        let line = m.own_line(node);
        let (win, tip) = line.map_or((node, node), |l| (l.head, l.tip));
        let win = win as WinId;
        let chat = m.inherited_options(tip);
        // As the composer does when it first shows the line, which comes after this.
        self.controls.follow(win, tip, || chat);
        let mut words = self.drafts.remove(&c.line);
        if self.composer_win == Some(c.line) {
            // What is in the box is its own from here on.
            self.composer_win = Some(win);
            words = self.drafts.remove(&win);
        }
        if let Some(words) = words {
            self.return_to_box(win, words, cx);
        }
        let message = Message::whole(c.sent);
        if message.is_empty() {
            return;
        }
        let options = self.controls.options(win);
        let Some(l) = self.live_mut() else { return };
        let runs = (l.model.index_of(tip)).map(|i| &l.model.nodes[i]);
        let runs = runs.filter(|n| n.status == clerse_protocol::NodeStatus::Streaming);
        if let Some(project) = runs.map(|n| n.project_id) {
            self.queue.hold(win, project, tip, message);
        } else {
            l.model.turn_options = options;
            let text = message.text.clone();
            let calls = l.model.submit_to(tip, message);
            l.send_all(calls);
            let chat = crate::btw::root_of(&l.model, node) as WinId;
            self.history.entry(chat).or_default().push(text);
            self.controls.sent(win);
        }
        self.keep_now(cx);
        cx.notify();
    }

    fn new_line_refused(&mut self, c: Coming, cx: &mut Context<Self>) {
        let home = self.home_of(&c);
        let typing = self.composer_win == Some(c.line);
        let caret = self.input.read(cx).caret();
        let mut words = self.take_words(&c, Some(home), cx);
        if c.sent.is_empty() && words.text == c.starts_with {
            words.text.clear();
        }
        let after = words.text.len() - caret.min(words.text.len());
        words.push_front(Message::whole(c.sent));
        if words.is_empty() {
            return;
        }
        let caret = typing.then(|| words.text.len() - after);
        let elsewhere = home == EMPTY_WIN && c.project != self.workspace;
        match c.project.filter(|_| elsewhere) {
            Some(p) => self.left.entry(p).or_default().new_chat.push_front(words),
            None => self.give_words(home, words, caret, cx),
        }
        let now = self.now_ms();
        self.words_back_ms = typing.then_some(now);
        if let Some(l) = self.live_mut() {
            if typing && let Some(from) = c.from.filter(|&n| l.model.index_of(n).is_some()) {
                l.model.select(Some(from));
            }
            l.model.say_words_back();
            l.dirty = true;
        }
        self.keep_now(cx);
        cx.notify();
    }

    /// What was typed for `c` and not sent, out of the box if it is there, which is then `to`'s.
    pub(crate) fn take_words(
        &mut self,
        c: &Coming,
        to: Option<WinId>,
        cx: &mut Context<Self>,
    ) -> Message {
        if self.composer_win == Some(c.line) {
            self.move_draft(to, cx);
        }
        self.drafts.remove(&c.line).unwrap_or_default()
    }

    /// The line the user came from when `c` was asked for.
    pub(crate) fn home_of(&self, c: &Coming) -> WinId {
        let m = self.live_ref().map(|l| &l.model);
        let line = |n: NodeId| m.and_then(|m| m.own_line(n)).map_or(n, |l| l.head);
        c.from.map_or(EMPTY_WIN, |n| line(n) as WinId)
    }

    /// Enter with `text`, before anything else has it. True: it is not to be sent. In a note that is on
    /// its way it is a line break; right after words came back from a refused window, it was meant for
    /// that window.
    pub(crate) fn not_for_this_chat(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let note = (self.live_ref()).is_some_and(|l| l.model.coming.typing_note());
        let back = self.words_back_ms.take();
        let just_back = back.is_some_and(|at| self.now_ms() - at < MODAL_GRACE_MS as f64);
        if !note && !just_back {
            return false;
        }
        let text = if note {
            format!("{text}\n")
        } else {
            text.into()
        };
        self.input.update(cx, |i, cx| {
            i.fill(text);
            cx.notify();
        });
        true
    }

    /// What the user typed so far for a window that is on its way: the selected window shows it where
    /// the box was. Nothing before the first key, for the daemon mostly answers sooner.
    pub(super) fn typed_for_coming(&self, cx: &App) -> Option<gpui::SharedString> {
        let coming = &self.live_ref()?.model.coming;
        let c = coming.at(coming.typing()?)?;
        let typed = self.input.read(cx).text();
        (typed != c.starts_with).then(|| typed.to_string().into())
    }

    /// The text box while its window is on its way: it is not drawn, and the keys still go through it.
    pub(super) fn box_without_window(&self) -> Option<impl IntoElement + use<>> {
        self.live_ref()?.model.coming.typing()?;
        let input = div()
            .w(clerse_theme::tokens::u(crate::canvas::layout::CHAT_MAX_W))
            .child(self.input.clone());
        Some(div().absolute().size_0().overflow_hidden().child(input))
    }
}
