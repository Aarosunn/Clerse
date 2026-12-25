use super::*;
use clerse_protocol::ViewId;

const COMING_TAG: u64 = 1 << 56;

#[derive(Debug, Clone)]
pub(crate) struct Coming {
    pub line: u64,
    call: Call,
    pub from: Option<NodeId>,
    pub home: Option<NodeId>,
    pub project: Option<ProjectId>,
    pub starts_with: String,
    pub sent: Vec<Message>,
    note: Option<ViewId>,
}

#[derive(Debug, Default)]
pub(crate) struct AllComing {
    waits: Vec<Coming>,
    typing: Option<u64>,
    pub settled: Vec<(Coming, Option<NodeId>)>,
    made: u64,
}

impl AllComing {
    pub(crate) fn typing(&self) -> Option<u64> {
        self.typing
    }

    pub(crate) fn leave(&mut self) {
        self.typing = None;
    }

    pub(crate) fn at(&self, line: u64) -> Option<&Coming> {
        let settled = self.settled.iter().map(|(c, _)| c);
        self.waits.iter().chain(settled).find(|c| c.line == line)
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = &Coming> {
        self.waits.iter()
    }

    fn take(&mut self, call: &Call) -> Option<Coming> {
        let i = (self.waits.iter()).position(|c| c.note.is_none() && c.call == *call)?;
        Some(self.waits.remove(i))
    }

    pub(super) fn note_is_there(&mut self, call: &Call, view: ViewId) {
        let mut waits = self.waits.iter_mut();
        if let Some(c) = waits.find(|c| c.note.is_none() && c.call == *call) {
            c.note = Some(view);
        }
    }

    pub(crate) fn typed_note(&self) -> Option<ViewId> {
        let typing = self.typing?;
        self.waits.iter().find(|c| c.line == typing)?.note
    }

    pub(crate) fn take_note(&mut self, view: ViewId) -> Option<Coming> {
        let i = self.waits.iter().position(|c| c.note == Some(view))?;
        Some(self.waits.remove(i))
    }

    pub(crate) fn take_left_notes(
        &mut self,
        views: &[clerse_protocol::View],
    ) -> Vec<(ViewId, Coming)> {
        let typed = self.typed_note();
        let made: Vec<ViewId> = (self.waits.iter().filter_map(|c| c.note))
            .filter(|id| Some(*id) != typed && views.iter().any(|v| v.id == *id))
            .collect();
        (made.into_iter())
            .filter_map(|id| Some((id, self.take_note(id)?)))
            .collect()
    }

    pub(crate) fn typing_note(&self) -> bool {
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

    pub(crate) fn settle_coming_files(&mut self) -> Vec<(u64, Message, String)> {
        let mut back = vec![];
        for c in &mut self.coming.waits {
            let reports = c.sent.iter_mut().map(|m| m.files.settle());
            let refused: Vec<_> = reports.filter_map(|r| r?.refusal()).collect();
            if let Some(why) = refused.into_iter().next() {
                let words = Message::whole(std::mem::take(&mut c.sent));
                back.push((c.line, words, why));
            }
        }
        back
    }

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
