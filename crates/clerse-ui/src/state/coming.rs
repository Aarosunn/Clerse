//! Windows the user asked for that the daemon has not made yet: a new chat, a branch, a note. The
//! keys belong to the new one from the click on. What is typed (and sent) waits under a stand-in
//! for its line; if the daemon refuses the window, the words go back to the box the user came from,
//! unsent.

use super::*;

const COMING_TAG: u64 = 1 << 56;

#[derive(Debug, Clone)]
pub struct Coming {
    /// Stands for its line until that has an id.
    pub line: u64,
    call: Call,
    /// The message selected when it was asked for: its chat gets the words of a refused one.
    pub from: Option<NodeId>,
    pub project: Option<ProjectId>,
    pub starts_with: String,
    /// Go out when it is there.
    pub sent: Vec<Message>,
}

#[derive(Debug, Default)]
pub struct AllComing {
    waits: Vec<Coming>,
    /// Has the text box and the keys; `None` once the user went elsewhere.
    typing: Option<u64>,
    /// Made (a message in its line) or refused (`None`): the workbench moves its words.
    pub settled: Vec<(Coming, Option<NodeId>)>,
    made: u64,
}

impl AllComing {
    pub fn typing(&self) -> Option<u64> {
        self.typing
    }

    /// It comes without taking the keys.
    pub fn leave(&mut self) {
        self.typing = None;
    }

    pub fn at(&self, line: u64) -> Option<&Coming> {
        let settled = self.settled.iter().map(|(c, _)| c);
        self.waits.iter().chain(settled).find(|c| c.line == line)
    }

    pub fn all(&self) -> impl Iterator<Item = &Coming> {
        self.waits.iter()
    }

    fn take(&mut self, call: &Call) -> Option<Coming> {
        let i = self.waits.iter().position(|c| c.call == *call)?;
        Some(self.waits.remove(i))
    }

    pub fn take_note(&mut self) -> Option<Coming> {
        let i = self.waits.iter().position(Coming::is_note)?;
        Some(self.waits.remove(i))
    }

    pub fn take_left_note(&mut self) -> Option<Coming> {
        let oldest = self.waits.iter().find(|c| c.is_note())?;
        if self.typing == Some(oldest.line) {
            return None;
        }
        self.take_note()
    }

    pub fn typing_note(&self) -> bool {
        self.typing
            .and_then(|l| self.at(l))
            .is_some_and(Coming::is_note)
    }
}

impl Coming {
    fn is_note(&self) -> bool {
        matches!(self.call, Call::ViewCreate { .. })
    }
}

impl Model {
    /// `call` makes a window the user goes on in: its box, which starts with `text`, has the keys
    /// from now on.
    pub(crate) fn go_to_new(&mut self, call: Call, text: String) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        self.disarm();
        self.focus_composer_over_card();
        self.coming.made += 1;
        let line = COMING_TAG | self.coming.made;
        if !text.is_empty() {
            self.first_texts.push((line as NodeId, text.clone()));
        }
        self.coming.waits.push(Coming {
            line,
            call: call.clone(),
            from: self.live_selected(),
            project: self.project,
            starts_with: text,
            sent: vec![],
        });
        self.coming.typing = Some(line);
        self.status.clear();
        vec![call]
    }

    /// True: the user goes there now, because the keys are in its box already, or because they
    /// stayed where they asked for it and type nowhere. `None`: nobody waited.
    pub(super) fn new_is_there(&mut self, call: &Call, id: NodeId) -> Option<bool> {
        let c = self.coming.take(call)?;
        let typing = self.coming.typing;
        let idle = typing.is_none() && self.mode == Mode::Normal;
        let go = typing == Some(c.line) || idle && self.stayed(c.from);
        if typing == Some(c.line) {
            self.coming.typing = None;
            self.focus_composer_over_card();
        }
        self.coming.settled.push((c, Some(id)));
        Some(go)
    }

    /// The daemon will not make the window of `call`, or nobody knows. True: one was waited for.
    pub(super) fn new_refused(&mut self, call: &Call) -> bool {
        let Some(c) = self.coming.take(call) else {
            return false;
        };
        self.coming.typing.take_if(|line| *line == c.line);
        self.coming.settled.push((c, None));
        true
    }

    pub(super) fn left_new(&mut self) {
        let from = self
            .coming
            .typing
            .and_then(|l| self.coming.at(l))
            .map(|c| c.from);
        if from.is_some_and(|from| !self.stayed(from)) {
            self.coming.leave();
        }
    }

    fn stayed(&self, from: Option<NodeId>) -> bool {
        match (self.selected, from) {
            (Some(now), Some(from)) => now == from || self.same_window(now, from),
            (now, from) => now == from,
        }
    }

    /// A `/` command stays in the box, as it may be about the window. False: the box is another's.
    pub(super) fn send_when_there(&mut self) -> bool {
        let Some(line) = self.coming.typing else {
            return false;
        };
        let command = self.prompt.text.starts_with('/');
        let Some(c) = self.coming.waits.iter_mut().find(|c| c.line == line) else {
            return false;
        };
        if command {
            self.status = "the new chat is on its way: send the command when it is there".into();
        } else {
            let (text, files) = (self.prompt.take(), std::mem::take(&mut self.attachments));
            c.sent.push(Message { text, files });
        }
        true
    }

    pub(crate) fn say_words_back(&mut self) {
        let why = match self.status_is_error() {
            true => self.status.trim_end_matches('.').to_string(),
            false => "it could not be made".into(),
        };
        self.notice(format!(
            "{why}: what you typed for it is back here, not sent"
        ));
    }
}
