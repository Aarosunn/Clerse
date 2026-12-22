//! One chat on a Codex thread: its messages, translated.

use super::connection::{Connection, Error, ThreadEnd, ThreadEvents};
use super::translate::{Event, Translator};
use super::wire::{Open, Opened, ThreadOptions};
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
        let session = Self {
            messages,
            translator: Translator::new(&opened.thread_id),
            ready: VecDeque::new(),
        };
        Ok((opened, session))
    }

    pub fn thread_id(&self) -> &str {
        self.messages.thread_id()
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
