//! The held queue: text sent while a turn runs waits here and goes out when it ends.

use super::*;

impl Workbench {
    /// The streaming reply of window `win`: its turn is running (live only).
    pub(super) fn running_reply(&self, win: WinId) -> Option<clerse_protocol::NodeId> {
        let l = self.live_ref()?;
        (l.model.nodes.iter())
            .filter(|n| n.status == clerse_protocol::NodeStatus::Streaming)
            .filter(|n| l.win_of_node.get(&n.id) == Some(&win))
            .map(|n| n.id)
            .max()
    }

    /// Held messages whose turn ended: a normal finish sends them to that reply (the window's
    /// tail) through the model; a stop or failure, or a chat closed meanwhile, puts them back in
    /// the text box, never sent.
    pub(super) fn pump_queue(&mut self, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let nodes = &l.model.nodes;
        let ended = self
            .queue
            .ended(|id| nodes.iter().find(|n| n.id == id).map(|n| n.status));
        let mut back = vec![];
        for (win, node, text, done) in ended {
            // A chat closed meanwhile gets no turn nobody sees: the text waits in its box.
            if done && !l.model.is_off_canvas(node) {
                l.model.turn_options = self.controls.options(win);
                let calls = l.model.submit_to(node, &text);
                l.send_all(calls);
            } else {
                back.push((win, text));
            }
        }
        for (win, text) in back {
            self.return_to_box(win, text, cx);
        }
    }

    /// The tray's edit (held text back into the box) or x (dropped).
    pub(super) fn queue_back(&mut self, win: WinId, edit: bool, cx: &mut Context<Self>) {
        if let Some(text) = self.queue.take(win)
            && edit
        {
            self.return_to_box(win, text, cx);
        }
        self.redraw_queue(cx);
    }

    /// The tray shows from the queue: have the next frame derive and sync it.
    pub(super) fn redraw_queue(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            l.dirty = true;
        }
        cx.notify();
    }

    /// Put `text` in front of whatever is typed for window `win`.
    pub(super) fn return_to_box(&mut self, win: WinId, text: String, cx: &mut Context<Self>) {
        // The input is one line: paragraphs join with a space (ponytail: no multi-line box yet).
        let text = text.replace("\n\n", " ");
        let join = |typed: &str| match typed.is_empty() {
            true => text.clone(),
            false => format!("{text} {typed}"),
        };
        if self.composer_win == Some(win) {
            let typed = self.input.read(cx).content.to_string();
            let all = join(&typed);
            self.input.update(cx, |i, cx| {
                i.set_text(all);
                cx.notify();
            });
        } else {
            let all = join(self.drafts.get(&win).map_or("", String::as_str));
            self.drafts.insert(win, all);
        }
    }

    /// Enter in the composer. A prompt the model sent on joins the history (a refused one comes
    /// back into the input instead); the same prompt twice in a row is kept once.
    pub(super) fn on_submit(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        // A turn is running in this window: hold the message instead of sending (an edit-and-resend
        // is not a continuation of the running turn: it goes to the daemon, which says `busy`).
        // A description (`E`) or a side question (`b`) is not a prompt at all: never held, never
        // sent as a turn later (review-6 #3).
        let resending = self.live_ref().is_some_and(|l| {
            l.model.resend.is_some() || l.model.desc_armed.is_some() || l.model.btw_armed
        });
        if !resending
            && let Some(win) = self.composer_win
            && let Some(node) = self.running_reply(win)
        {
            if !text.trim().is_empty() {
                self.queue.hold(win, node, &text);
            }
            self.recall = None;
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
            sent = !calls.is_empty();
            l.send_all(calls);
        });
        self.recall = None;
        let text = text.trim();
        let history = self.history.entry(self.history_key()).or_default();
        if sent && history.last().map(String::as_str) != Some(text) {
            history.push(text.into());
        }
    }

    /// Up (`step` < 0) / Down in the composer: show the older / newer sent prompt. Up stops on
    /// the oldest; Down past the newest puts back the draft that was being typed.
    pub(super) fn recall(&mut self, step: i32, cx: &mut Context<Self>) {
        // Up with messages held: take them back into the box to edit.
        if step < 0
            && self.recall.is_none()
            && let Some(win) = self.composer_win
            && let Some(text) = self.queue.take(win)
        {
            self.return_to_box(win, text, cx);
            self.redraw_queue(cx);
            return;
        }
        // `at == history.len()` stands for the draft.
        let history = self
            .history
            .get(&self.history_key())
            .cloned()
            .unwrap_or_default();
        let (at, draft) = match self.recall.take() {
            Some(r) => r,
            None if step < 0 && !history.is_empty() => {
                (history.len(), self.input.read(cx).content.to_string())
            }
            None => return,
        };
        let at = if step < 0 {
            at.saturating_sub(1)
        } else {
            at + 1
        };
        let text = match history.get(at) {
            Some(t) => {
                self.recall = Some((at, draft));
                t.clone()
            }
            None => draft,
        };
        self.input.update(cx, |i, cx| {
            i.set_text(text);
            cx.notify();
        });
    }
}
