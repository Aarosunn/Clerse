use super::*;
use crate::chat::queue::Message;

const KEPT: &str = "the description you typed is kept: E shows it again";

#[derive(Default)]
pub(crate) struct Describing {
    in_box: Option<InBox>,
    half_typed: HashMap<NodeId, String>,
}

struct InBox {
    chat: NodeId,
    line_of_message: WinId,
    stored: String,
}

impl Describing {
    pub(crate) fn chat_in_box(&self) -> Option<NodeId> {
        self.in_box.as_ref().map(|b| b.chat)
    }

    pub(crate) fn message_goes_to(&mut self, line: WinId, from: WinId) {
        for b in self.in_box.iter_mut().filter(|b| b.line_of_message == from) {
            b.line_of_message = line;
        }
    }

    pub(super) fn forget_half_typed(&mut self, of: impl Fn(NodeId) -> bool) {
        self.half_typed.retain(|chat, _| !of(*chat));
    }

    pub(crate) fn half_typed(&self) -> &HashMap<NodeId, String> {
        &self.half_typed
    }
}

impl Workbench {
    pub(crate) fn has_message_box(&self, win: WinId) -> bool {
        self.composer_win == Some(win) && self.describing.in_box.is_none()
    }

    pub(crate) fn description_takes_box(&mut self, cx: &mut Context<Self>) {
        if self.describing.in_box.is_some() {
            return;
        }
        let Some(m) = self.live_mut().map(|l| &mut l.model) else {
            return;
        };
        let Some(chat) = m.desc_armed else { return };
        let stored = m.description_of(chat).to_owned();
        let shown = m.prompt.take();
        let files = std::mem::take(&mut m.attachments);
        let text = self.take_message_from_walk(cx);
        let message = Message { text, files };
        let line_of_message = self.composer_win.unwrap_or(EMPTY_WIN);
        if message != Message::default() {
            let waiting = self.drafts.entry(line_of_message).or_default();
            waiting.push_front(message);
        }
        let shown = self.describing.half_typed.remove(&chat).unwrap_or(shown);
        self.describing.in_box = Some(InBox {
            chat,
            line_of_message,
            stored,
        });
        self.fill_box(shown, cx);
    }

    pub(crate) fn message_back_when_described(&mut self, cx: &mut Context<Self>) {
        let armed = self.live_ref().and_then(|l| l.model.desc_armed);
        if self.describing.chat_in_box() != armed {
            self.message_takes_box(cx);
        }
    }

    pub(crate) fn cancel_description(&mut self, cx: &mut Context<Self>) {
        if self.describing.in_box.is_some() {
            self.fill_box(String::new(), cx);
            self.message_takes_box(cx);
        }
    }

    pub(crate) fn message_takes_box(&mut self, cx: &mut Context<Self>) {
        let Some(was) = self.describing.in_box.take() else {
            return;
        };
        let typed = self.input.read(cx).text().to_owned();
        let half = !typed.trim().is_empty() && typed.trim() != was.stored.trim();
        let waiting = self.drafts.remove(&was.line_of_message);
        let Message { text, files } = waiting.unwrap_or_default();
        self.fill_box(text, cx);
        let Some(m) = self.live_mut().map(|l| &mut l.model) else {
            return;
        };
        m.leave_description();
        m.attachments.splice(0..0, files);
        if half {
            m.status = KEPT.into();
            self.describing.half_typed.insert(was.chat, typed);
        }
    }

    pub(super) fn fill_box(&mut self, text: String, cx: &mut Context<Self>) {
        self.input.update(cx, |i, cx| {
            i.fill(text);
            cx.notify();
        });
    }
}
