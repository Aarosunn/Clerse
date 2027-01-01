use super::parser::{CliEvent, CommandIs};
use crate::drivers::event::{DriverEvent, FromPhone};

const REFUSED: &str = "Claude Code did not take a message from your phone.";
const TOO_LATE: &str =
    "A message from your phone came after remote control was switched off, so it was stopped.";

struct Begun {
    id: String,
    over: bool,
}

#[derive(Default)]
pub(super) struct Phone {
    is_reached: bool,
    was_reached: bool,
    queued: Vec<String>,
    late: Vec<String>,
    begun: Vec<Begun>,
    session: Option<String>,
    ours: Option<String>,
    ours_started: bool,
    pub runs: bool,
    pub ahead: bool,
}

impl Phone {
    pub(super) fn reach(&mut self, is_reached: bool) {
        self.is_reached = is_reached;
        self.was_reached |= is_reached;
    }

    pub(super) fn is_reached(&self) -> bool {
        self.is_reached
    }

    pub(super) fn we_send(&mut self, id: Option<String>) {
        (self.ours, self.ours_started) = (id, false);
    }

    pub(super) fn waits(&self) -> bool {
        !self.queued.is_empty()
    }

    pub(super) fn has_begun(&self) -> bool {
        !self.begun.is_empty()
    }

    pub(super) fn has_ours(&self) -> bool {
        self.ours_started
    }

    pub(super) fn is_unanswered(&self) -> bool {
        self.has_begun() && self.begun.iter().all(|b| b.over)
    }

    pub(super) fn take(&mut self) -> FromPhone {
        FromPhone {
            ids: self.begun.drain(..).map(|b| b.id).collect(),
            session: self.session.clone(),
            text: None,
            files: vec![],
        }
    }

    pub(super) fn our_message_begins(
        &mut self,
        (id, now, session): (String, CommandIs, Option<String>),
        rests: bool,
        tell: &mut impl FnMut(DriverEvent),
    ) -> bool {
        if self.ours.as_ref() == Some(&id) {
            let begins = now == CommandIs::Started && !self.ours_started;
            self.ours_started |= begins;
            return begins;
        }
        match now {
            CommandIs::Queued if self.is_reached => self.queued.push(id),
            CommandIs::Queued if self.was_reached => self.late.push(id),
            CommandIs::Queued => {}
            CommandIs::Started => {
                let is_late = forget(&mut self.late, &id);
                if is_late && rests {
                    tell(DriverEvent::Notice(TOO_LATE.into()));
                } else if forget(&mut self.queued, &id) || is_late {
                    self.session = session;
                    self.begun.push(Begun { id, over: false });
                }
            }
            CommandIs::Completed => {
                forget(&mut self.queued, &id);
                (self.begun.iter_mut().filter(|b| b.id == id)).for_each(|b| b.over = true);
            }
            CommandIs::Cancelled | CommandIs::Refused => {
                let begun = self.begun.len();
                self.begun.retain(|b| b.id != id);
                let was_known = forget(&mut self.queued, &id) || self.begun.len() < begun;
                if was_known && now == CommandIs::Refused {
                    tell(DriverEvent::Notice(REFUSED.into()));
                }
            }
        }
        false
    }
}

fn forget(ids: &mut Vec<String>, id: &str) -> bool {
    let at = ids.iter().position(|known| known == id);
    at.map(|at| ids.remove(at)).is_some()
}

pub(super) fn says_more(ev: &CliEvent) -> bool {
    matches!(
        ev,
        CliEvent::Init { .. }
            | CliEvent::Requesting
            | CliEvent::MessageStart
            | CliEvent::AssistantModel(_)
            | CliEvent::ThinkingStart
            | CliEvent::ThinkingDelta(_)
            | CliEvent::AssistantThinking(_)
            | CliEvent::TextStart
            | CliEvent::TextDelta(_)
            | CliEvent::AssistantText(_)
            | CliEvent::ToolStart { .. }
            | CliEvent::ToolUse { .. }
            | CliEvent::Result { .. }
    )
}
