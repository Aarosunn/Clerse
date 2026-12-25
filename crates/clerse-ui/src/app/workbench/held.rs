use std::sync::Arc;

use super::*;
use crate::chat::queue::{Held, Message, Until};
use crate::undo::{Cleared, Local};

fn many(held: &Held) -> (String, &'static str) {
    match held.paragraphs.len() {
        1 => ("1 queued message".into(), "it"),
        n => (format!("{n} queued messages"), "them"),
    }
}

impl Workbench {
    pub(crate) fn running_reply(&self, win: WinId) -> Option<clerse_protocol::NodeId> {
        let l = self.live_ref()?;
        let win = l.win_of_line(win);
        (l.model.nodes.iter())
            .filter(|n| n.status == clerse_protocol::NodeStatus::Streaming)
            .filter(|n| l.win_of_node.get(&n.id) == Some(&win) && !l.hidden.contains(&n.id))
            .map(|n| n.id)
            .max()
    }

    fn next_waits_for(&self, win: WinId) -> Option<(NodeId, Until)> {
        let queued = || self.queue.waits(win);
        let unheard = || self.live_ref()?.model.waits_for(win as NodeId);
        (self.running_reply(win).map(|node| (node, Until::ReplyEnds)))
            .or_else(queued)
            .or_else(unheard)
    }

    fn next_waits_for_files(&self) -> Option<(NodeId, Until)> {
        let m = &self.live_ref()?.model;
        let may_go = m.connected && m.coming.typing().is_none() && !m.attachments.all_read();
        let tip = m.send_target(m.live_selected().filter(|_| may_go)?)?;
        Some((tip, Until::FilesAreRead))
    }

    fn settle_files(&mut self, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let drafts = self.drafts.values_mut().map(|d| &mut d.files);
        let new_chats = self.left.values_mut().map(|l| &mut l.new_chat.files);
        let boxes = std::iter::once(&mut l.model.attachments).chain(drafts);
        let reports: Vec<_> = (boxes.chain(new_chats))
            .filter_map(crate::chat::files::Files::settle)
            .collect();
        for report in &reports {
            l.model.say_attached(report);
        }
        if !reports.is_empty() {
            self.drafts.retain(|_, d| !d.is_empty());
        }
        let calls = l.model.settle_first_message();
        l.send_all(calls);
        let mut back = l.model.settle_coming_files();
        back.extend(self.queue.settle());
        for (_, _, why) in &back {
            l.model.notice(format!("not sent: {why}"));
        }
        for (win, message, _) in back {
            self.return_to_box(win, message, cx);
        }
    }

    pub(crate) fn turn_stopped(&mut self, node: clerse_protocol::NodeId, cx: &mut Context<Self>) {
        for (win, message) in self.queue.stop(node) {
            self.return_to_box(win, message, cx);
        }
        self.redraw_queue(cx);
    }

    fn queue_follows(&mut self, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let (went_on, away): (Vec<_>, _) = (std::mem::take(&mut l.model.went_on).into_iter())
            .partition(|(node, _)| l.model.index_of(*node).is_some());
        l.model.went_on = away;
        l.dirty |= !went_on.is_empty();
        let m = &l.model;
        for (node, message) in went_on {
            let win = m.own_line(node).map_or(node, |l| l.head) as WinId;
            if let Some(project) = m.message(node).map(|n| n.project_id) {
                self.queue.went_on(win, project, node, message);
            }
        }
        let back = self.queue.follow(|held| m.next_of(held));
        l.dirty |= !back.is_empty();
        for (win, message) in back {
            self.return_to_box(win, message, cx);
        }
    }

    pub(crate) fn pump_queue(&mut self, cx: &mut Context<Self>) {
        self.settle_files(cx);
        self.queue_follows(cx);
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let m = &l.model;
        let ended = self.queue.ended(
            |id| m.index_of(id).map(|i| m.nodes[i].status),
            |project| m.nodes_of == Some(project),
        );
        let mut back = vec![];
        let mut sent_wins = vec![];
        let any = !ended.is_empty();
        for (win, node, message, send) in ended {
            if send && !l.model.is_off_canvas(node) {
                if let Some(line) = l.model.own_line(win as NodeId) {
                    let chat = || l.model.inherited_options(line.tip);
                    self.controls.follow(win, line.tip, chat);
                }
                l.model.turn_options = self.controls.options(win);
                let text = message.text.clone();
                let calls = l.model.submit_to(node, message);
                if !calls.is_empty() || l.model.turn_waits(node) {
                    sent_wins.push((win, text));
                }
                l.send_all(calls);
            } else {
                let behind = self.queue.clear(win).map_or(vec![], |h| h.paragraphs);
                let all = std::iter::once(message).chain(behind).collect();
                back.push((win, Message::whole(all)));
            }
        }
        for (win, text) in sent_wins {
            self.controls.sent(win);
            *self.queue_slide.entry(win).or_default() += 1;
            let chat = self.history_key_of(win);
            self.history.entry(chat).or_default().push(text);
        }
        for (win, message) in back {
            self.return_to_box(win, message, cx);
        }
        self.take_returned(cx);
        if any {
            self.keep_now(cx);
        }
    }

    pub(crate) fn take_returned(&mut self, cx: &mut Context<Self>) {
        self.queue_follows(cx);
        let Some(m) = self.live_mut().map(|l| &mut l.model) else {
            return;
        };
        m.take_spill();
        if m.returned.is_empty() {
            return;
        }
        let all = std::mem::take(&mut m.returned);
        let (here, away) = (all.into_iter()).partition(|(node, _)| m.index_of(*node).is_some());
        m.returned = away;
        let here: Vec<(NodeId, Message)> = here;
        let of = |m: &crate::state::Model, node| m.own_line(node).map_or(node, |l| l.head) as WinId;
        let here: Vec<_> = (here.into_iter())
            .map(|(node, message)| (of(m, node), message))
            .collect();
        for (win, message) in here {
            self.return_to_box(win, message, cx);
        }
    }

    pub(crate) fn queue_edit(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(message) = self.queue.take(win) {
            self.return_to_box(win, message, cx);
        }
        self.take_from_folder(win, window, cx);
        self.redraw_queue(cx);
    }

    fn take_from_folder(
        &mut self,
        line: WinId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let shown = self.live_ref().map(|l| l.win_of_line(line));
        shown.is_some_and(|win| self.folder_not_now(win, window, cx))
    }

    pub(crate) fn queue_clear(&mut self, win: WinId, window: &Window, cx: &mut Context<Self>) {
        let Some(held) = self.queue.clear(win).map(Arc::new) else {
            return;
        };
        let (many, them) = many(&held);
        let input = self.input.read(cx);
        let in_box = input.focus.is_focused(window);
        self.typed_when_cleared = in_box.then(|| input.text().to_string());
        let key = if in_box { "ctrl-z" } else { "u" };
        if let Some(l) = self.live_mut() {
            let cleared = Cleared { win, held };
            let step = Local::Queue {
                cleared,
                back: false,
            };
            l.model.act_local(&format!("remove {many}"), step);
            l.model.status = format!("{many} removed, {key} brings {them} back");
        }
        self.keep_now(cx);
        self.redraw_queue(cx);
    }

    pub(crate) fn undo_queue_clear(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let input = self.input.read(cx);
        let same = input.focus.is_focused(window)
            && (self.typed_when_cleared.as_deref()).is_some_and(|text| text == input.text());
        let next = self.live_ref().and_then(|l| {
            let step = l.model.undo.next(l.model.surface()?, true)?;
            step.local.as_ref()
        });
        if !same || !matches!(next, Some(Local::Queue { .. })) {
            return false;
        }
        self.with_live(window, cx, |l| {
            let calls = l.model.undo();
            l.send_all(calls);
        });
        true
    }

    pub(crate) fn apply_queue(&mut self, was: &Cleared, back: bool, cx: &mut Context<Self>) {
        self.typed_when_cleared = None;
        let (win, held) = (was.win, Held::clone(&was.held));
        let (many, _) = many(&held);
        let status = if back {
            let node = self.live_ref().and_then(|l| l.model.message(held.node));
            let runs = node.is_some_and(|n| n.status == clerse_protocol::NodeStatus::Streaming);
            if runs && self.queue.put_back(win, held.clone()) {
                None
            } else {
                self.return_to_box(win, held.whole(), cx);
                Some(format!("the reply is over: {many} back in the text box"))
            }
        } else {
            let gone = !self.queue.clear_again(win, &held);
            gone.then(|| "those messages are not in the queue any more".into())
        };
        if let Some(l) = self.live_mut()
            && let Some(status) = status
        {
            l.model.status = status;
        }
        self.keep_now(cx);
        self.redraw_queue(cx);
    }

    pub(crate) fn redraw_queue(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            l.dirty = true;
        }
        cx.notify();
    }

    pub(crate) fn on_submit(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.not_for_this_chat(&text, cx) {
            return;
        }
        let resending = self
            .live_ref()
            .is_some_and(|l| l.model.resend.is_some() || l.model.desc_armed.is_some());
        if !resending
            && let Some(win) = self.composer_win
            && let Some(waits) = (self.next_waits_for(win)).or_else(|| {
                self.next_waits_for_files()
                    .filter(|_| !text.trim().is_empty())
            })
        {
            if !text.trim().is_empty()
                && let Source::Live(l) = &mut self.source
                && let Some(project) = l.model.project
            {
                let files = std::mem::take(&mut l.model.attachments);
                let message = Message { text, files };
                self.queue.hold_until(win, project, waits, message);
            }
            if let Some(h) = self.history.get_mut(&self.history_key()) {
                h.reset();
            }
            self.redraw_queue(cx);
            self.keep_now(cx);
            return;
        }
        let mut sent = false;
        let options = self
            .composer_win
            .map_or_default(|w| self.controls.options(w));
        self.with_live(window, cx, |l| {
            l.model.turn_options = options;
            let calls = l.model.submit(&text);
            sent = l.model.prompt.text.is_empty() && l.model.returned.is_empty();
            l.send_all(calls);
        });
        let key = self.history_key();
        let history = self.history.entry(key).or_default();
        if sent {
            history.push(text.trim());
            if let Some(win) = self.composer_win {
                self.controls.sent(win);
            }
        } else {
            history.reset();
        }
        self.keep_now(cx);
    }

    fn seed_history(&mut self, key: WinId) {
        let needs = self
            .history
            .get(&key)
            .is_none_or(crate::chat::SentHistory::is_empty);
        if !needs {
            return;
        }
        let Some(l) = self.live_ref() else {
            return;
        };
        let mut msgs: Vec<(clerse_protocol::NodeId, String)> = l
            .model
            .nodes
            .iter()
            .filter(|n| {
                crate::derive::written(n)
                    && n.status != clerse_protocol::NodeStatus::Draft
                    && !n.content.text.trim().is_empty()
                    && l.win_of_node.get(&n.id) == Some(&key)
            })
            .map(|n| (n.id, n.content.text.clone()))
            .collect();
        msgs.sort_by_key(|(id, _)| *id);
        let h = self.history.entry(key).or_default();
        for (_, text) in msgs {
            h.push(text);
        }
    }

    pub(crate) fn recall(&mut self, step: i32, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.input.read(cx).text().to_string();
        let key = self.history_key();
        if step < 0
            && current.is_empty()
            && !self
                .history
                .get(&key)
                .is_some_and(crate::chat::SentHistory::is_walking)
            && let Some(win) = self.composer_win
        {
            if let Some(message) = self.queue.pop_last(win) {
                self.return_to_box(win, message, cx);
                self.redraw_queue(cx);
                return;
            }
            if self.take_from_folder(win, window, cx) {
                return;
            }
        }
        self.seed_history(key);
        let history = self.history.entry(key).or_default();
        let next = if step < 0 {
            history.up(&current).map(str::to_string)
        } else {
            history.down().map(str::to_string)
        };
        let Some(text) = next else {
            return;
        };
        self.input.update(cx, |i, cx| {
            i.recall(text);
            cx.notify();
        });
    }
}
