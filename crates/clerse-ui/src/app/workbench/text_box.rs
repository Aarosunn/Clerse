//! ADR 0004, "Who owns input": which line has the one text box, and how words get to the line they
//! are for.

use std::cell::{Cell, RefCell};

use super::*;
use crate::chat::attach::PickedFile;
use crate::chat::queue::Message;
use crate::state::MODAL_GRACE_MS;
use crate::state::coming::Coming;

pub(crate) struct Reading {
    to: Cell<BoxAt>,
    files: RefCell<Option<Vec<PickedFile>>>,
}

pub(super) struct SendAfterReading {
    to: BoxAt,
    what: Asked,
}

enum Asked {
    Send(String),
    NotSent { why: String },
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
        window.focus(&input);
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

    pub(crate) fn read_begins(&mut self, to: BoxAt) -> Rc<Reading> {
        let reading = Rc::new(Reading {
            to: Cell::new(to),
            files: RefCell::new(None),
        });
        self.files_in_reading.push(reading.clone());
        reading
    }

    pub(crate) fn read_ends(
        &mut self,
        reading: &Reading,
        files: Vec<PickedFile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        reading.files.replace(Some(files));
        while let Some((to, files)) = self.next_read_in_picked_order() {
            if let Err(why) = self.attach_read(to, files, window, cx) {
                self.do_not_send(to, &why);
            }
        }
        let asked = std::mem::take(&mut self.sends_after_reading).into_iter();
        let (wait, ready): (Vec<_>, Vec<_>) = asked.partition(|s| self.reads_files_for(s.to));
        self.sends_after_reading = wait;
        for asked in ready {
            self.send_asked(asked, cx);
        }
    }

    fn next_read_in_picked_order(&mut self) -> Option<(BoxAt, Vec<PickedFile>)> {
        let all = &self.files_in_reading;
        let first_of_its_box = |i: usize| !all[..i].iter().any(|r| r.to.get() == all[i].to.get());
        let next = (0..all.len()).find(|&i| all[i].files.borrow().is_some() && first_of_its_box(i));
        let read = self.files_in_reading.remove(next?);
        Some((read.to.get(), read.files.take()?))
    }

    pub(super) fn reads_files_for(&self, to: BoxAt) -> bool {
        self.files_in_reading.iter().any(|r| r.to.get() == to)
    }

    pub(super) fn send_after_reading(&mut self, text: String, cx: &mut Context<Self>) {
        let to = self.box_now();
        self.input.update(cx, |i, cx| {
            i.fill(text.clone());
            cx.notify();
        });
        self.sends_after_reading.retain(|s| s.to != to);
        let what = Asked::Send(text);
        self.sends_after_reading.push(SendAfterReading { to, what });
        if let Some(l) = self.live_mut() {
            l.model.status = "the message is sent when its files are read".into();
        }
        self.redraw_queue(cx);
    }

    fn do_not_send(&mut self, to: BoxAt, why: &str) {
        for s in self.sends_after_reading.iter_mut().filter(|s| s.to == to) {
            s.what = Asked::NotSent { why: why.into() };
        }
    }

    fn send_asked(&mut self, asked: SendAfterReading, cx: &mut Context<Self>) {
        let to = asked.to;
        let in_box = to == self.box_now();
        let why = match asked.what {
            Asked::NotSent { why } => why,
            Asked::Send(text) if in_box && self.input.read(cx).text() == text => {
                return (self.input).update(cx, crate::chat::note_editor::NoteEditor::submit_now);
            }
            Asked::Send(text) if !in_box && self.send_draft(to, &text) => {
                self.redraw_queue(cx);
                return self.keep_now(cx);
            }
            Asked::Send(_) => "the message was changed or left while its files were read".into(),
        };
        if let Some(l) = self.live_mut() {
            l.model.notice(format!("not sent: {why}"));
        }
        self.redraw_queue(cx);
    }

    fn send_draft(&mut self, from: BoxAt, text: &str) -> bool {
        let win = from.line.filter(|_| from.project == self.workspace);
        let win = win.filter(|w| self.drafts.get(w).is_some_and(|d| d.text == text));
        let Some((win, project)) = win.zip(from.project) else {
            return false;
        };
        let waits = self.next_waits_for(win);
        let tip = self.live_ref().and_then(|l| {
            let tip = l.model.own_line(win as NodeId)?.tip;
            let open = l.model.takes_a_message(tip) && !l.model.is_off_canvas(tip);
            open.then_some(tip)
        });
        if let Some(waits) = waits
            && let Some(message) = self.drafts.remove(&win)
        {
            self.queue.hold_until(win, project, waits, message);
            return true;
        }
        if let Some(tip) = tip
            && let Some(message) = self.drafts.remove(&win)
        {
            self.send_to(win, tip, message);
            return true;
        }
        false
    }

    fn send_to(&mut self, win: WinId, tip: NodeId, message: Message) {
        let options = self.controls.options(win);
        let Some(l) = self.live_mut() else { return };
        l.model.turn_options = options;
        let text = message.text.clone();
        let calls = l.model.submit_to(tip, message);
        l.send_all(calls);
        let chat = crate::btw::root_of(&l.model, tip) as WinId;
        self.history.entry(chat).or_default().push(text);
        self.controls.sent(win);
    }

    pub(super) fn words_go_to_another_chat(
        &mut self,
        line: WinId,
        project: Option<clerse_protocol::ProjectId>,
        now: BoxAt,
    ) {
        let was = BoxAt {
            line: Some(line),
            project,
        };
        self.do_not_send(was, "the message was left while its files were read");
        self.box_becomes(line, project, now);
    }

    pub(super) fn box_becomes(
        &mut self,
        line: WinId,
        project: Option<clerse_protocol::ProjectId>,
        now: BoxAt,
    ) {
        let line = Some(line);
        let was = BoxAt { line, project };
        for s in self.sends_after_reading.iter_mut().filter(|s| s.to == was) {
            s.to = now;
        }
        let picking = self.open_file_pickers.iter().map(|p| &**p);
        let reading = self.files_in_reading.iter().map(|r| &r.to);
        for ticket in picking.chain(reading).filter(|t| t.get() == was) {
            ticket.set(now);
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
        let Some(l) = self.live_ref() else { return };
        let runs = (l.model.index_of(tip)).map(|i| &l.model.nodes[i]);
        let runs = runs.filter(|n| n.status == clerse_protocol::NodeStatus::Streaming);
        if let Some(project) = runs.map(|n| n.project_id) {
            self.queue.hold(win, project, tip, message);
        } else {
            self.send_to(win, tip, message);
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
        self.words_go_to_another_chat(c.line, c.project, now);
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
