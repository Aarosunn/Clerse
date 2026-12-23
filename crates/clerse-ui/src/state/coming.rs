//! Windows the user asked for that the daemon has not made yet: a new chat, a branch, a note. The
//! keys belong to the new one from the click on. What is typed (and sent) until it is there waits
//! under a stand-in for its line, and goes to it when it comes. If the daemon refuses it, the words
//! go back to the box the user came from, unsent.

use super::*;
use clerse_protocol::ViewId;

/// Marks a stand-in among the lines, which are node ids.
const COMING_TAG: u64 = 1 << 56;

/// One window that is on its way.
#[derive(Debug, Clone)]
pub struct Coming {
    /// Stands for its line until that has an id.
    pub line: u64,
    /// What makes it.
    call: Call,
    /// The message selected when it was asked for: its chat gets the words of a refused one.
    pub from: Option<NodeId>,
    /// The head of that message's line then: with another workspace open its line is not known.
    pub home: Option<NodeId>,
    /// The workspace it is made in: another one may be open by now.
    pub project: Option<ProjectId>,
    /// What its box starts with (a branch from a message: that message).
    pub starts_with: String,
    /// Enter was pressed on these: they go out when it is there.
    pub sent: Vec<Message>,
    /// The note that was made for it, which is not on the canvas yet.
    note: Option<ViewId>,
}

#[derive(Debug, Default)]
pub struct AllComing {
    /// Oldest first.
    waits: Vec<Coming>,
    /// The one that has the text box and the keys; `None` once the user went elsewhere.
    typing: Option<u64>,
    /// It is there (a message in its line), or refused (`None`): the workbench moves its words.
    pub settled: Vec<(Coming, Option<NodeId>)>,
    made: u64,
}

impl AllComing {
    /// The line that has the text box, while it is on its way.
    pub fn typing(&self) -> Option<u64> {
        self.typing
    }

    /// The user went elsewhere: it comes without taking the keys.
    pub fn leave(&mut self) {
        self.typing = None;
    }

    /// The one behind stand-in `line`.
    pub fn at(&self, line: u64) -> Option<&Coming> {
        let settled = self.settled.iter().map(|(c, _)| c);
        self.waits.iter().chain(settled).find(|c| c.line == line)
    }

    /// Every message that waits for its window.
    pub fn all(&self) -> impl Iterator<Item = &Coming> {
        self.waits.iter()
    }

    /// The oldest one that `call` makes waits no more.
    fn take(&mut self, call: &Call) -> Option<Coming> {
        let i = (self.waits.iter()).position(|c| c.note.is_none() && c.call == *call)?;
        Some(self.waits.remove(i))
    }

    /// `call` made note `view`: the words typed for it are that one's.
    pub(super) fn note_is_there(&mut self, call: &Call, view: ViewId) {
        let mut waits = self.waits.iter_mut();
        if let Some(c) = waits.find(|c| c.note.is_none() && c.call == *call) {
            c.note = Some(view);
        }
    }

    /// The new note that the user is typing.
    pub fn typed_note(&self) -> Option<ViewId> {
        let typing = self.typing?;
        self.waits.iter().find(|c| c.line == typing)?.note
    }

    /// What waited for new note `view`.
    pub fn take_note(&mut self, view: ViewId) -> Option<Coming> {
        let i = self.waits.iter().position(|c| c.note == Some(view))?;
        Some(self.waits.remove(i))
    }

    /// What waited for the new notes among `views` that the user is not typing.
    pub fn take_left_notes(&mut self, views: &[clerse_protocol::View]) -> Vec<(ViewId, Coming)> {
        let typed = self.typed_note();
        let made: Vec<ViewId> = (self.waits.iter().filter_map(|c| c.note))
            .filter(|id| Some(*id) != typed && views.iter().any(|v| v.id == *id))
            .collect();
        (made.into_iter())
            .filter_map(|id| Some((id, self.take_note(id)?)))
            .collect()
    }

    /// The keys are on their way to a new note, where Enter is a line break.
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
    /// `call` makes a window the user goes on in: its box, which starts with `text`, has the keys from
    /// now on.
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
        let from = self.live_selected();
        let home = from.and_then(|n| self.own_line(n)).map(|l| l.head);
        self.coming.waits.push(Coming {
            line,
            call: call.clone(),
            from,
            home,
            project: self.project,
            starts_with: text,
            sent: vec![],
            note: None,
        });
        self.coming.typing = Some(line);
        self.status.clear();
        vec![call]
    }

    /// `call` made its window, whose line has message `id`. True: the user goes there now, because the
    /// keys are in its box already, or because they stayed where they asked for it and type nowhere. `None`: nobody
    /// waited.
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

    /// Another chat was selected: the user is there now, not in the window that is on its way.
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

    /// The selection is in the chat it was in when message `from` was selected.
    fn stayed(&self, from: Option<NodeId>) -> bool {
        match (self.selected, from) {
            (Some(now), Some(from)) => now == from || self.same_window(now, from),
            (now, from) => now == from,
        }
    }

    /// Enter in the box of a window that is not there yet: the text goes out when it is. A `/` command
    /// stays in the box, as it may be about the window. False: the box is another's.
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

    /// The words typed for a window of workspace `of` that was refused are back in a box there: say
    /// so, after the reason.
    pub(crate) fn say_words_back(&mut self, of: Option<ProjectId>) {
        let why = match self.status_is_error() {
            true => self.status.trim_end_matches('.').to_string(),
            false => "it could not be made".into(),
        };
        let place = match self.projects.iter().find(|p| Some(p.id) == of) {
            Some(p) if of != self.project => format!("in workspace {}", p.name),
            _ => "here".into(),
        };
        self.notice(format!(
            "{why}: what you typed for it is back {place}, not sent"
        ));
    }
}
