//! One chat on a Codex thread: its messages, translated.

use super::connection::{AskNumber, Connection, Error, ThreadEnd, ThreadEvents};
use super::translate::{Event, Translator};
use super::wire::{Answer, Open, Opened, ThreadOptions};
use std::collections::VecDeque;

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
    /// chat was opened on. The only way to it from outside this driver, because only the translator
    /// knows whether the user could see all that `Allow` allows: an edit's diff is not in its ask.
    #[allow(dead_code)] // Until Codex's cards offer it.
    pub async fn answer(
        &self,
        connection: &Connection,
        ask: AskNumber,
        answer: &Answer,
    ) -> Result<(), Error> {
        if *answer == Answer::Allow {
            match self.translator.can_allow(ask) {
                Some(true) => {}
                Some(false) => return Err(Error::WrongAnswer),
                None => return Err(Error::AskGone),
            }
        }
        connection.answer(self.thread_id(), ask, answer).await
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
