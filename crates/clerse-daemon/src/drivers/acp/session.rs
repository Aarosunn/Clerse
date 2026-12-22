//! One chat on an ACP session: its messages, translated.

use super::connection::{Connection, Error, SessionEnd, SessionEvents};
use super::translate::{Event, Translator};
use super::wire::{Open, Opened, SessionOptions};
use std::collections::VecDeque;

pub struct Session {
    messages: SessionEvents,
    translator: Translator,
    ready: VecDeque<Event>,
}

impl Session {
    pub async fn open(
        connection: &Connection,
        open: &Open,
        options: &SessionOptions,
    ) -> Result<(Opened, Self), Error> {
        let (opened, messages) = connection.open_session(open, options).await?;
        let session = Self {
            messages,
            translator: Translator::new(&opened.settings),
            ready: VecDeque::new(),
        };
        Ok((opened, session))
    }

    pub fn session_id(&self) -> &str {
        self.messages.session_id()
    }

    /// The next event; after the last one, why there are no more. Cancel safe.
    pub async fn next(&mut self) -> Result<Event, SessionEnd> {
        loop {
            if let Some(event) = self.ready.pop_front() {
                return Ok(event);
            }
            let said = self.messages.next().await?;
            self.translator.push(said, &mut self.ready);
        }
    }
}
