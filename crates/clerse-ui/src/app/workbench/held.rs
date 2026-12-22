//! The held queue: text sent while a turn runs waits here and goes out when it ends.

use super::*;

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
        for (win, text) in self.queue.stop(node) {
            self.return_to_box(win, text, cx);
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
        for (win, node, text, send) in ended {
            // A chat closed meanwhile gets no turn nobody sees: the text waits in its box.
            if send && !l.model.is_off_canvas(node) {
                l.model.turn_options = self.controls.options(win);
                let calls = l.model.submit_to(node, &text);
                if !calls.is_empty() || l.model.turn_waits(node) {
                    sent_wins.push((win, text));
                }
                l.send_all(calls);
            } else {
                back.push((win, text));
            }
        }
        // Texts the model gives back, each to the box of its own window.
        for (node, text) in std::mem::take(&mut l.model.returned) {
            match l.win_of_node.get(&node) {
                Some(&win) => back.push((l.line_in(win), text)),
                None => l.model.restore_prompt(&text),
            }
        }
        for (win, text) in sent_wins {
            self.controls.set_cache_reset(win, false);
            *self.queue_slide.entry(win).or_default() += 1;
            self.history
                .entry(self.history_key())
                .or_default()
                .push(text);
        }
        for (win, text) in back {
            self.return_to_box(win, text, cx);
        }
    }

    /// The tray's edit (held text back into the box) or x (dropped).
    pub(crate) fn queue_back(&mut self, win: WinId, edit: bool, cx: &mut Context<Self>) {
        if let Some(text) = self.queue.take(win)
            && edit
        {
            self.return_to_box(win, text, cx);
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

    /// Put `text` in front of whatever is typed for window `win`.
    pub(crate) fn return_to_box(&mut self, win: WinId, text: String, cx: &mut Context<Self>) {
        // Ahead of anything typed, as a paragraph of its own (artifact `queueBack`).
        let join = |typed: &str| match typed.trim().is_empty() {
            true => text.clone(),
            false => format!("{text}\n\n{typed}"),
        };
        if self.composer_win == Some(win) {
            let typed = self.input.read(cx).text().to_string();
            let all = join(&typed);
            self.input.update(cx, |i, cx| {
                i.fill(all);
                cx.notify();
            });
        } else {
            let all = join(self.drafts.get(&win).map_or("", String::as_str));
            self.drafts.insert(win, all);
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
                && let Some(project) = self.live_ref().and_then(|l| l.model.project)
            {
                self.queue.hold(win, project, node, &text);
            }
            if let Some(h) = self.history.get_mut(&self.history_key()) {
                h.reset();
            }
            self.redraw_queue(cx);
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
            sent = l.model.prompt.text.is_empty(); // refused, it stays there
            l.send_all(calls);
        });
        let key = self.history_key();
        let history = self.history.entry(key).or_default();
        if sent {
            history.push(text.trim());
            if let Some(win) = self.composer_win {
                self.controls.set_cache_reset(win, false);
            }
        } else {
            history.reset();
        }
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
            && let Some(text) = self.queue.pop_last(win)
        {
            self.return_to_box(win, text, cx);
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
