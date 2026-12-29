use super::*;
use clerse_protocol::{Session, SessionOpened};

#[derive(Debug, Default)]
pub(crate) struct Resume {
    asked: Option<ProjectId>,
    listed: Option<Result<Vec<Session>, String>>,
    opening: Vec<Opening>,
    words_back: bool,
}

#[derive(Debug)]
struct Opening {
    call: Call,
    project: ProjectId,
    typed: String,
    from: Option<NodeId>,
    waits: Waits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Waits {
    Answer,
    Messages(NodeId),
    Canvas(NodeId),
}

impl Resume {
    pub(super) fn connection_lost(&mut self) {
        self.asked = None;
        self.opening.retain(|o| o.waits == Waits::Answer);
    }

    pub(super) fn brings_back(&self, call: &Call) -> bool {
        self.opening.iter().any(|o| o.asked_for(call))
    }
}

impl Opening {
    fn asked_for(&self, call: &Call) -> bool {
        match (call, self.waits) {
            (Call::CanvasShow { node_id, .. }, Waits::Canvas(chat)) => *node_id == chat,
            _ => self.call == *call,
        }
    }
}

impl Model {
    pub(crate) fn sessions_request(&mut self) -> Option<Call> {
        let project_id = self.project.filter(|_| self.listens())?;
        let on_its_way = self.resume.asked.replace(project_id) == Some(project_id);
        (!on_its_way).then_some(Call::SessionList { project_id })
    }

    pub(super) fn sessions_answered(&mut self, of: ProjectId, result: Result<Value, RpcError>) {
        if self.resume.asked != Some(of) {
            return;
        }
        self.resume.asked = None;
        if self.project == Some(of) {
            let read = |list| parse(list).ok_or_else(|| UNREAD.to_string());
            self.resume.listed = Some(result.map_err(|e| e.message).and_then(read));
        }
    }

    pub(crate) fn take_sessions(&mut self) -> Option<Result<Vec<Session>, String>> {
        self.resume.listed.take()
    }

    pub(crate) fn open_session(
        &mut self,
        account_id: AccountId,
        session_id: String,
        typed: String,
    ) -> Option<Vec<Call>> {
        if !self.connected {
            self.status = "not connected".into();
            return None;
        }
        let project = self.project?;
        let call = Call::SessionOpen {
            project_id: project,
            account_id,
            session_id,
        };
        let opening = &mut self.resume.opening;
        let before = opening.iter().position(|o| o.call == call);
        let (waits, calls) = match before.map(|i| opening.remove(i)) {
            Some(before) => (before.waits, vec![]),
            None => (Waits::Answer, vec![call.clone()]),
        };
        opening.push(Opening {
            call,
            project,
            typed,
            from: self.selected,
            waits,
        });
        Some(calls)
    }

    pub(super) fn session_opened(&mut self, call: &Call, value: Value) {
        let Some(SessionOpened { chat_id }) = parse(value) else {
            self.unread(call);
            return self.session_refused(call);
        };
        if let Some(o) = self.resume.opening.iter_mut().find(|o| o.call == *call) {
            o.waits = Waits::Messages(chat_id);
            self.status.clear();
        }
    }

    pub(super) fn go_to_opened_session(&mut self) {
        let Some(last) = self.resume.opening.pop() else {
            return;
        };
        let opening = &mut self.resume.opening;
        opening.retain(|o| o.waits == Waits::Answer);
        if let Some(waits) = self.waits_on(&last) {
            self.resume.opening.push(Opening { waits, ..last });
        }
    }

    fn waits_on(&mut self, o: &Opening) -> Option<Waits> {
        let (Waits::Messages(chat) | Waits::Canvas(chat)) = o.waits else {
            return Some(o.waits);
        };
        let in_it = self.selected.and_then(|at| self.root_of(at)) == Some(chat);
        let here = self.view == View::Canvas && self.project == Some(o.project);
        if !here || !in_it && !self.stayed(o.from) {
            return None;
        }
        if self.index_of(chat).is_none() {
            return Some(o.waits);
        }
        if self.is_off_canvas(chat) {
            if o.waits != Waits::Canvas(chat) {
                self.view_calls.push(Call::CanvasShow {
                    project_id: o.project,
                    node_id: chat,
                });
            }
            return Some(Waits::Canvas(chat));
        }
        self.select_window(chat);
        self.focus_composer_over_card();
        None
    }

    pub(super) fn session_refused(&mut self, call: &Call) {
        let opening = &mut self.resume.opening;
        let Some(i) = opening.iter().position(|o| o.asked_for(call)) else {
            return;
        };
        let Opening {
            from,
            typed,
            project,
            ..
        } = opening.remove(i);
        match from {
            Some(from) => self.returned.push((from, typed.as_str().into())),
            None => {
                self.first_returned.push(picked_mode::FirstMessage {
                    project,
                    prompt: typed,
                    options: Default::default(),
                    attachments: vec![],
                });
                self.first_returned_to_box();
            }
        }
        self.resume.words_back = true;
    }

    pub(crate) fn take_session_words_back(&mut self) -> bool {
        std::mem::take(&mut self.resume.words_back)
    }
}
