//! One chat on a Codex thread: its messages, translated.

use super::connection::{AskNumber, Connection, Error, ThreadEnd, ThreadEvents};
use super::translate::{Event, Translator};
use super::wire::{Answer, Open, Opened, ThreadOptions};
use std::collections::VecDeque;
use std::sync::Arc;

pub struct Session {
    messages: ThreadEvents,
    translator: Translator,
    ready: VecDeque<Event>,
}

impl Session {
    pub async fn open(
        connection: &Connection,
        open: &Open,
        options: &ThreadOptions,
    ) -> Result<(Opened, Self), Error> {
        let (opened, messages) = connection.open_thread(open, options).await?;
        Ok((opened, Self::new(messages)))
    }

    pub(super) fn new(messages: ThreadEvents) -> Self {
        Self {
            translator: Translator::new(messages.thread_id()),
            messages,
            ready: VecDeque::new(),
        }
    }

    pub fn thread_id(&self) -> &str {
        self.messages.thread_id()
    }

    /// Answers an ask of this chat, as [`Connection::answer`] does; `connection` is the one the
    /// chat was opened on. The only caller of that, because only the translator knows whether the
    /// user could see all that `Allow` allows: an edit's diff is not in its ask. It looks now; the
    /// returned future sends, after the connection has looked whether that is still the diff.
    pub fn answer(
        &self,
        connection: &Arc<Connection>,
        ask: AskNumber,
        answer: Answer,
    ) -> impl Future<Output = Result<(), Error>> + Send + use<> {
        let may = match (&answer, self.translator.can_allow(ask)) {
            (Answer::Allow, Some(false)) => Err(Error::WrongAnswer),
            (Answer::Allow, None) => Err(Error::AskGone),
            (Answer::Allow, Some(true)) | (Answer::Deny | Answer::Choices(_), _) => Ok(()),
        };
        let (connection, thread) = (connection.clone(), self.thread_id().to_owned());
        async move {
            may?;
            connection.answer(&thread, ask, &answer).await
        }
    }

    /// Says that a turn of ours comes now (a message, or a compaction): any other is
    /// [`Event::SelfTurn`]. Before the request, because the turn can start before its reply.
    pub fn sent(&mut self) {
        self.translator.sent(true);
    }

    /// Codex refused what [`Self::sent`] announced.
    pub fn not_sent(&mut self) {
        self.translator.sent(false);
    }

    /// The next event; after the last one, why there are no more. Cancel safe.
    pub async fn next(&mut self) -> Result<Event, ThreadEnd> {
        loop {
            if let Some(event) = self.ready.pop_front() {
                return Ok(event);
            }
            let message = self.messages.next().await?;
            self.translator.push(message, &mut self.ready);
        }
    }
}
