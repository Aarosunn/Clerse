//! The one text box: which line has it, and how the user's words get into the right one.
//!
//! `composer_win` says whose text is in it, and follows the selection when the scene is derived. Code
//! that puts words in names the line they are for ([`Workbench::give_words`]): if the box is another's
//! by then, they go to that line's draft. Code that has the user type somewhere else goes through
//! [`Workbench::type_in`].

use super::*;
use crate::chat::queue::Message;

impl Workbench {
    /// The user goes on typing in window `win`: it is selected, the text box is its own, and has the
    /// keys. All of it in one step: were the box still another's, the words would go to that chat.
    pub(crate) fn type_in(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        self.win_event(WinEvent::Select(win), window, cx);
        if !self.is_selected(win) {
            return;
        }
        self.refresh(cx);
        let input = self.input.read(cx).focus.clone();
        window.focus(&input);
        self.adopt_focus(window, cx);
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
}
