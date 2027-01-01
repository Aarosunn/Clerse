use std::sync::Arc;

use super::*;
use crate::app::client::Incoming;
use crate::chat::SentHistory;
use crate::chat::queue::{Held, Message, Until};
use crate::undo::{Cleared, Local};

const CHANGED_MEANWHILE: &str =
    "not sent: the text box changed while the app looked for the folder";

pub(super) struct SendsAfterLook {
    look: u64,
    submitted: String,
    draft: String,
    left_in_box: BoxHolds,
}

#[derive(PartialEq)]
struct BoxHolds {
    at: BoxAt,
    selected_line: Option<NodeId>,
    edits: Option<NodeId>,
    message: Message,
}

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

    fn queue_stays_with_wiped(&mut self) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let wiped: Vec<NodeId> = l.model.wiped_windows().collect();
        for head in wiped {
            let held = self.queue.clear(head as WinId);
            (l.model.returned).extend(held.map(|h| (head, h.whole())));
        }
    }

    pub(crate) fn pump_queue(&mut self, cx: &mut Context<Self>) {
        self.forget_erased(cx);
        self.queue_stays_with_wiped();
        self.queue_follows(cx);
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let m = &l.model;
        let ended = self.queue.ended(
            |id| match m.window_is_wiped(id) {
                true => Some(clerse_protocol::NodeStatus::Streaming),
                false => m.index_of(id).map(|i| m.nodes[i].status),
            },
            |project| m.nodes_of == Some(project),
        );
        let mut back = vec![];
        let mut sent_wins = vec![];
        let any = !ended.is_empty();
        for (win, node, message, send) in ended {
            let goes = send && !l.model.is_off_canvas(node);
            if goes && !l.model.lacks_a_repo(Some(node)) {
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
            self.sent_history(Some(win)).push(text);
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
        let (here, away) = (all.into_iter())
            .partition(|(node, _)| m.index_of(*node).is_some() && !m.is_looked_up(*node));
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
        let mut any = false;
        self.with_live(window, cx, |l| {
            let shown = l.win_of_line(line);
            let wins = &l.win_of_node;
            any = (l.model).take_back_kept(|n| wins.get(&n) == Some(&shown));
        });
        any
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
        self.sends_after_look = None;
        if self.not_for_this_chat(&text, cx) {
            return;
        }
        if let Some(line) = self.composer_win.filter(|_| self.sees_also_open(cx)) {
            return self.branch_here(line, text, window, cx);
        }
        let wiped = (self.live_ref().zip(self.composer_win))
            .is_some_and(|(l, line)| l.model.window_is_wiped(l.win_of_line(line) as NodeId));
        if wiped && !text.trim().is_empty() {
            return self.with_live(window, cx, |l| {
                l.model.prompt.set(&text);
                l.model.status = "not sent: this chat is being wiped, press Enter again".into();
            });
        }
        let resending = self
            .live_ref()
            .is_some_and(|l| l.model.resend.is_some() || l.model.desc_armed.is_some());
        if !resending && !text.trim().is_empty() && self.box_waits_for_files() {
            return self.with_live(window, cx, |l| {
                l.model.prompt.set(&text);
                l.model.status = "not sent: a file was still being read, press Enter again".into();
            });
        }
        self.refused_drop = None;
        let stays = !text.trim().is_empty() && self.lacks_a_repo(self.composer_win);
        if !resending
            && !stays
            && let Some(win) = self.composer_win
            && let Some(waits) = self.next_waits_for(win)
        {
            if !text.trim().is_empty()
                && let Source::Live(l) = &mut self.source
                && let Some(project) = l.model.project
            {
                let files = std::mem::take(&mut l.model.attachments);
                let message = Message { text, files };
                self.queue.hold_until(win, project, waits, message);
                self.shows_what_he_sends(win, cx);
            }
            self.end_walk();
            self.redraw_queue(cx);
            self.keep_now(cx);
            return;
        }
        let (mut sent, mut look) = (false, None);
        let draft = self.typed(cx);
        let describes = self.describing.chat_in_box().is_some();
        let options = self
            .composer_win
            .map_or_default(|w| self.controls.options(w));
        self.with_live(window, cx, |l| {
            l.model.turn_options = options;
            let calls = l.model.submit(&text);
            sent = l.model.prompt.text.is_empty() && l.model.returned.is_empty();
            let looks = matches!(calls[..], [clerse_protocol::Call::RepoList { .. }]);
            let written = l.ask(calls);
            look = written.first().copied().filter(|_| looks);
        });
        self.sends_after_look =
            look.zip(self.box_holds(cx))
                .map(|(look, left_in_box)| SendsAfterLook {
                    look,
                    submitted: text.clone(),
                    draft,
                    left_in_box,
                });
        self.end_walk();
        if sent && !describes {
            self.sent_history(self.composer_win).push(text.trim());
            if let Some(win) = self.composer_win {
                self.controls.sent(win);
                self.shows_what_he_sends(win, cx);
            }
        }
        self.keep_now(cx);
    }

    fn lacks_a_repo(&self, line: Option<WinId>) -> bool {
        let chat = line.filter(|win| *win != EMPTY_WIN);
        let live = self.live_ref();
        live.is_some_and(|l| l.model.lacks_a_repo(chat.map(|win| win as NodeId)))
    }

    fn box_holds(&self, cx: &gpui::App) -> Option<BoxHolds> {
        let model = &self.live_ref()?.model;
        let line = model.live_selected().and_then(|id| model.line_of(id));
        Some(BoxHolds {
            at: self.box_now(),
            selected_line: line.map(|line| line.head),
            edits: model.resend,
            message: Message {
                text: self.input.read(cx).text().to_owned(),
                files: model.attachments.clone(),
            },
        })
    }

    pub(super) fn hear_one(&mut self, msg: Incoming) -> Option<SendsAfterLook> {
        let answers = msg.answers();
        let l = self.live_mut()?;
        l.on_incoming(msg);
        if !l.model.connected {
            self.sends_after_look = None;
        }
        let waited = (self.sends_after_look).take_if(|s| answers == Some(s.look))?;
        (!self.lacks_a_repo(waited.left_in_box.at.line)).then_some(waited)
    }

    pub(super) fn send_if_unchanged(
        &mut self,
        waited: SendsAfterLook,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let unchanged = self.box_holds(cx).as_ref() == Some(&waited.left_in_box);
        let Some(l) = self.live_mut() else { return };
        if unchanged && !l.model.says_also_open() {
            self.input.update(cx, |i, _| i.fill(waited.draft));
            return self.on_submit(waited.submitted, window, cx);
        }
        if !unchanged {
            l.model.status = CHANGED_MEANWHILE.into();
        }
        l.dirty = true;
        cx.notify();
    }

    pub(crate) fn typed(&self, cx: &gpui::App) -> String {
        let shown = self.input.read(cx).text();
        let history = self.history.get(&self.history_key(self.composer_win));
        history.map_or_else(|| shown.to_string(), |h| h.typed(shown))
    }

    pub(crate) fn draft_is_picked(&self) -> bool {
        let history = self.history.get(&self.history_key(self.composer_win));
        history.is_some_and(|h| h.draft_is_picked)
    }

    pub(crate) fn take_message_from_walk(&mut self, cx: &gpui::App) -> String {
        let message = self.typed(cx);
        if self.draft_is_picked() {
            self.wipe_picked.extend(self.composer_win);
        }
        self.end_walk();
        message
    }

    pub(crate) fn end_walk(&mut self) {
        if let Some(h) = self.history.get_mut(&self.history_key(self.composer_win)) {
            h.reset();
        }
    }

    pub(crate) fn sent_history(&mut self, win: Option<WinId>) -> &mut SentHistory {
        let chat = self.history_key(win);
        let empty = self.history.get(&chat).is_none_or(SentHistory::is_empty);
        let before = if empty { self.sent_in(chat) } else { vec![] };
        let history = self.history.entry(chat).or_default();
        for text in before {
            history.push(text);
        }
        history
    }

    fn sent_in(&self, chat: WinId) -> Vec<String> {
        let Some(l) = self.live_ref() else {
            return vec![];
        };
        let mut chats = HashMap::new();
        let mut in_chat = |win: WinId| {
            let root = || crate::btw::root_of(&l.model, win as NodeId) as WinId;
            *chats.entry(win).or_insert_with(root) == chat
        };
        let mut sent: Vec<_> = (l.model.nodes.iter())
            .filter(|n| {
                crate::derive::written(n)
                    && n.status != clerse_protocol::NodeStatus::Draft
                    && !n.content.text.trim().is_empty()
                    && l.win_of_node.get(&n.id).is_some_and(|&win| in_chat(win))
            })
            .collect();
        sent.sort_by_key(|n| n.id);
        sent.into_iter().map(|n| n.content.text.clone()).collect()
    }

    pub(crate) fn recall(&mut self, step: i32, window: &mut Window, cx: &mut Context<Self>) {
        if self.describing.chat_in_box().is_some() {
            return;
        }
        let current = self.input.read(cx).text().to_string();
        let key = self.history_key(self.composer_win);
        if step < 0
            && current.is_empty()
            && !self.history.get(&key).is_some_and(SentHistory::is_walking)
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
        let win = self.composer_win;
        let picked = win.is_some_and(|win| self.wipe_picked.contains(&win));
        let history = self.sent_history(win);
        let walked = history.is_walking();
        let next = if step < 0 {
            history.up(&current).map(str::to_string)
        } else {
            history.down().map(str::to_string)
        };
        let Some(text) = next else {
            return;
        };
        if !walked {
            history.draft_is_picked = picked;
        } else if !history.is_walking() && std::mem::take(&mut history.draft_is_picked) {
            self.wipe_picked.extend(win);
        }
        self.input.update(cx, |i, cx| {
            i.recall(text);
            cx.notify();
        });
    }
}
