//! The held queue: text sent while a turn runs waits here and goes out when it ends.

use super::*;
use crate::chat::queue::Message;

impl Workbench {
    /// The streaming reply in window `win` (or the one that shows line `win`): its turn is running
    /// (live only). A docked branch that is not shown has a turn of its own.
    pub(crate) fn running_reply(&self, win: WinId) -> Option<clerse_protocol::NodeId> {
        let l = self.live_ref()?;
        let win = l.win_of_line(win);
        (l.model.nodes.iter())
            .filter(|n| n.status == clerse_protocol::NodeStatus::Streaming)
            .filter(|n| l.win_of_node.get(&n.id) == Some(&win) && !l.hidden.contains(&n.id))
            .map(|n| n.id)
            .max()
    }

    /// The user stopped reply `node`: what was held for its end is back in the text box at once
    /// (artifact `stopTurn`). A message sent from now on waits only for the stop ([`Queue::stop`]).
    ///
    /// [`Queue::stop`]: crate::chat::queue::Queue::stop
    pub(crate) fn turn_stopped(&mut self, node: clerse_protocol::NodeId, cx: &mut Context<Self>) {
        for (win, message) in self.queue.stop(node) {
            self.return_to_box(win, message, cx);
        }
        self.redraw_queue(cx);
    }

    /// Held messages whose turn ended: a normal finish sends them to that reply (the window's
    /// tail) through the model, and so does the stop they were sent after. A failure, a stop from
    /// elsewhere or a chat closed meanwhile puts them back in the text box, never sent.
    pub(crate) fn pump_queue(&mut self, cx: &mut Context<Self>) {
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
            // A chat closed meanwhile gets no turn nobody sees: the text waits in its box.
            if send && !l.model.is_off_canvas(node) {
                l.model.turn_options = self.controls.options(win);
                let text = message.text.clone();
                let calls = l.model.submit_to(node, message);
                if !calls.is_empty() || l.model.turn_waits(node) {
                    sent_wins.push((win, text));
                }
                l.send_all(calls);
            } else {
                back.push((win, message));
            }
        }
        for (win, text) in sent_wins {
            self.controls.sent(win);
            *self.queue_slide.entry(win).or_default() += 1;
            self.history
                .entry(self.history_key())
                .or_default()
                .push(text);
        }
        for (win, message) in back {
            self.return_to_box(win, message, cx);
        }
        self.take_returned(cx);
        if any {
            self.keep_now(cx);
        }
    }

    /// Messages the model gives back, each to the box of its own line. One whose workspace is not
    /// open (or whose chat is deleted: undo brings it back) waits until it is there.
    pub(crate) fn take_returned(&mut self, cx: &mut Context<Self>) {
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

    /// The tray's edit (held text back into the box) or x (dropped).
    pub(crate) fn queue_back(&mut self, win: WinId, edit: bool, cx: &mut Context<Self>) {
        if let Some(message) = self.queue.take(win)
            && edit
        {
            self.return_to_box(win, message, cx);
        }
        self.redraw_queue(cx);
    }

    /// The tray shows from the queue: have the next frame derive and sync it.
    pub(crate) fn redraw_queue(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            l.dirty = true;
        }
        cx.notify();
    }

    /// Put `message` in front of whatever is typed for window `win`, its files before the ones there.
    pub(crate) fn return_to_box(&mut self, win: WinId, message: Message, cx: &mut Context<Self>) {
        if self.composer_win == Some(win) {
            let Message { text, files } = message;
            let input = self.input.read(cx);
            let (typed, caret) = (input.text().to_string(), input.caret());
            self.input.update(cx, |i, cx| {
                let all = Message::in_front(&text, &typed);
                // The caret stays where it was in what is typed.
                let at = all.len() - (typed.len() - caret).min(all.len());
                i.fill_at(all, at);
                cx.notify();
            });
            if let Some(l) = self.live_mut() {
                l.model.attachments.splice(0..0, files);
            }
        } else {
            self.drafts.entry(win).or_default().push_front(message);
        }
    }

    /// Enter in the composer. A prompt the model sent on joins the history (a refused one comes
    /// back into the input instead); the same prompt twice in a row is kept once.
    pub(crate) fn on_submit(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        // A turn is running in this window: hold the message instead of sending (an edit-and-resend
        // is not a continuation of the running turn: it goes to the daemon, which says `busy`).
        // A description (`E`) or a side question (`b`) is not a prompt at all: never held, never
        // sent as a turn later.
        let resending = self.live_ref().is_some_and(|l| {
            l.model.resend.is_some() || l.model.desc_armed.is_some() || l.model.btw_armed
        });
        if !resending
            && let Some(win) = self.composer_win
            && let Some(node) = self.running_reply(win)
        {
            if !text.trim().is_empty()
                && let Source::Live(l) = &mut self.source
                && let Some(project) = l.model.project
            {
                let files = std::mem::take(&mut l.model.attachments);
                let message = Message { text, files };
                self.queue.hold(win, project, node, message);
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
            .map(|w| self.controls.options(w))
            .unwrap_or_default();
        self.with_live(window, cx, |l| {
            l.model.turn_options = options;
            let calls = l.model.submit(&text);
            // Refused, it stays there or goes back.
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

    /// Seed `SentHistory` for `key` from existing sent user nodes in the live model if empty.
    fn seed_history(&mut self, key: WinId) {
        let needs = self.history.get(&key).is_none_or(|h| h.is_empty());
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

    /// Up (`step` < 0) / Down in the composer: show the older / newer sent prompt (M68).
    /// Up in an empty box while messages are queued pops the last queued message to edit (M70).
    pub(crate) fn recall(&mut self, step: i32, cx: &mut Context<Self>) {
        let current = self.input.read(cx).text().to_string();
        let key = self.history_key();
        // M70: Up in an empty box edits the last queued message.
        if step < 0
            && current.is_empty()
            && !self.history.get(&key).is_some_and(|h| h.is_walking())
            && let Some(win) = self.composer_win
            && let Some(message) = self.queue.pop_last(win)
        {
            self.return_to_box(win, message, cx);
            self.redraw_queue(cx);
            return;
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
