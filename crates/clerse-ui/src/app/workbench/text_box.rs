//! ADR 0004, "Who owns input": which line has the one text box, and how words get to the line they
//! are for.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use clerse_protocol::AttachmentInput;
use futures::channel::mpsc::Receiver;

use super::*;
use crate::chat::attach::NotAttached;
use crate::chat::queue::Message;
use crate::chat::slash::sessions::wipe_query;
use crate::state::MODAL_GRACE_MS;
use crate::state::coming::Coming;

type FilesRead = Receiver<Result<AttachmentInput, NotAttached>>;

pub(crate) struct Dropped {
    pub(crate) nth: u64,
    pub(crate) files: FilesRead,
}

pub(crate) struct Reading {
    to: Cell<BoxAt>,
    drops: RefCell<VecDeque<Dropped>>,
}

impl Reading {
    pub(crate) fn to(&self) -> BoxAt {
        self.to.get()
    }

    pub(crate) fn next_drop(&self) -> Option<Dropped> {
        self.drops.borrow_mut().pop_front()
    }
}

impl Workbench {
    pub(crate) fn type_in(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        self.win_event(WinEvent::Select(win), window, cx);
        if !self.is_selected(win) {
            return;
        }
        self.leave_coming(cx);
        self.refresh(cx);
        let input = self.input.read(cx).focus.clone();
        window.focus(&input, cx);
        self.adopt_focus(window, cx);
    }

    pub(crate) fn leave_coming(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && l.model.coming.typing().is_some()
        {
            l.model.coming.leave();
            l.dirty = true;
            self.refresh(cx);
        }
    }

    pub(crate) fn return_to_box(&mut self, win: WinId, message: Message, cx: &mut Context<Self>) {
        self.give_words(win, message, None, cx);
    }

    pub(crate) fn give_words(
        &mut self,
        win: WinId,
        message: Message,
        caret: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if !self.has_message_box(win) {
            return self.drafts.entry(win).or_default().push_front(message);
        }
        let Message { text, files } = message;
        let typed = self.take_message_from_walk(cx);
        self.input.update(cx, |i, cx| {
            let all = Message::in_front(&text, &typed);
            let after = i.text().len() - i.caret();
            match (caret, all.strip_suffix(i.text())) {
                (None, Some(front)) => i.put_in_front(front, cx),
                (caret, _) => {
                    let at = caret.unwrap_or(all.len() - after.min(all.len()));
                    i.fill_at(all, at);
                }
            }
            cx.notify();
        });
        if let Some(l) = self.live_mut() {
            l.model.attachments.splice(0..0, files);
        }
    }

    pub(crate) fn box_now(&self) -> BoxAt {
        BoxAt {
            line: self.composer_win,
            project: self.workspace,
        }
    }

    pub(crate) fn files_asked(&mut self) -> Rc<Cell<BoxAt>> {
        let to = Rc::new(Cell::new(self.box_now()));
        self.open_file_pickers.push(to.clone());
        to
    }

    pub(crate) fn files_come(&mut self, to: Rc<Cell<BoxAt>>) -> BoxAt {
        self.open_file_pickers.retain(|p| !Rc::ptr_eq(p, &to));
        to.get()
    }

    pub(crate) fn read_begins(&mut self, to: BoxAt, dropped: Dropped) -> Option<Rc<Reading>> {
        if let Some(reading) = self.files_in_reading.iter().find(|r| r.to() == to) {
            reading.drops.borrow_mut().push_back(dropped);
            return None;
        }
        let reading = Rc::new(Reading {
            to: Cell::new(to),
            drops: RefCell::new([dropped].into()),
        });
        self.files_in_reading.push(reading.clone());
        Some(reading)
    }

    pub(crate) fn read_ends(&mut self, reading: &Rc<Reading>) {
        self.files_in_reading.retain(|r| !Rc::ptr_eq(r, reading));
    }

    pub(crate) fn still_reads(&self, reading: &Rc<Reading>) -> bool {
        (self.files_in_reading.iter()).any(|r| Rc::ptr_eq(r, reading))
    }

    pub(super) fn stop_reading_for(&mut self, line: impl Fn(WinId) -> bool) {
        (self.files_in_reading).retain(|r| !r.to().line.is_some_and(&line));
        self.refused_drop
            .take_if(|r| r.at.get().line.is_some_and(&line));
    }

    pub(crate) fn away_from_box(&self, to: BoxAt) -> Option<WinId> {
        to.line.filter(|_| to != self.box_now())
    }

    pub(super) fn box_waits_for_files(&self) -> bool {
        (self.files_in_reading.iter()).any(|r| self.away_from_box(r.to()).is_none())
    }

    pub(crate) fn files_at(&mut self, to: BoxAt) -> Option<&mut Vec<AttachmentInput>> {
        match (self.away_from_box(to), to.project) {
            (None, _) => self.live_mut().map(|l| &mut l.model.attachments),
            (Some(EMPTY_WIN), Some(project)) => {
                Some(&mut self.left.entry(project).or_default().new_chat.files)
            }
            (Some(line), _) => Some(&mut self.drafts.entry(line).or_default().files),
        }
    }

    pub(crate) fn box_becomes(
        &mut self,
        line: WinId,
        project: Option<clerse_protocol::ProjectId>,
        now: BoxAt,
    ) {
        if self.wipe_picked.remove(&line) {
            self.wipe_picked.extend(now.line);
        }
        let line = Some(line);
        let picking = self.open_file_pickers.iter().map(|p| &**p);
        let reading = self.files_in_reading.iter().map(|r| &r.to);
        let refused = self.refused_drop.iter().map(|r| &r.at);
        for to in picking.chain(reading).chain(refused) {
            if to.get() == (BoxAt { line, project }) {
                to.set(now);
            }
        }
    }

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
        let now = BoxAt {
            line: Some(win),
            project: c.project,
        };
        self.box_becomes(c.line, c.project, now);
        self.controls.follow(win, tip, || chat);
        let mut words = self.drafts.remove(&c.line);
        if self.composer_win == Some(c.line) {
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
            self.sent_history(Some(node as WinId)).push(text);
            self.controls.sent(win);
        }
        self.keep_now(cx);
        cx.notify();
    }

    fn new_line_refused(&mut self, c: Coming, cx: &mut Context<Self>) {
        let home = self.home_of(&c);
        let now = BoxAt {
            line: Some(home),
            project: c.project,
        };
        self.box_becomes(c.line, c.project, now);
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
            Some(p) => {
                let left = self.left.entry(p).or_default();
                left.new_chat.push_front(words);
                left.wipe_picked |= self.wipe_picked.remove(&home);
            }
            None => self.give_words(home, words, caret, cx),
        }
        let now = self.now_ms();
        self.refused_words_back_at = typing.then_some(now);
        if let Some(l) = self.live_mut() {
            if typing && let Some(from) = c.from.filter(|&n| l.model.index_of(n).is_some()) {
                l.model.select(Some(from));
            }
            l.model.say_words_back(c.project);
            l.dirty = true;
        }
        self.keep_now(cx);
        cx.notify();
    }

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

    pub(crate) fn home_of(&self, c: &Coming) -> WinId {
        let m = self.live_ref().map(|l| &l.model);
        let line = c.from.and_then(|n| m?.own_line(n)).map(|l| l.head);
        line.or(c.home).map_or(EMPTY_WIN, |n| n as WinId)
    }

    pub(crate) fn not_for_this_chat(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let note = (self.live_ref()).is_some_and(|l| l.model.coming.typing_note());
        let back = self.refused_words_back_at.take();
        let just_back = back.is_some_and(|at| self.now_ms() - at < MODAL_GRACE_MS as f64);
        let wipes = wipe_query(text).is_some_and(|words| !words.is_empty());
        if !note && !just_back && !wipes {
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

    pub(super) fn typed_for_coming(&self, cx: &App) -> Option<gpui::SharedString> {
        let coming = &self.live_ref()?.model.coming;
        let c = coming.at(coming.typing()?)?;
        let typed = self.input.read(cx).text();
        (typed != c.starts_with).then(|| typed.to_string().into())
    }

    pub(super) fn box_without_window(&self) -> Option<impl IntoElement + use<>> {
        self.live_ref()?.model.coming.typing()?;
        let input = div()
            .w(clerse_theme::tokens::u(crate::canvas::layout::CHAT_MAX_W))
            .child(self.input.clone());
        Some(div().absolute().size_0().overflow_hidden().child(input))
    }
}
