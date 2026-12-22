//! One chat on a Codex thread: its messages translated, and what a stopped turn leaves behind
//! cleaned up.

use super::connection::{Connection, Error, ThreadEnd, ThreadEvents};
use super::translate::{Event, Translator};
use super::wire::{Open, Opened, ThreadOptions};
use std::collections::VecDeque;
use std::sync::Arc;

pub struct Session {
    connection: Arc<Connection>,
    messages: ThreadEvents,
    translator: Translator,
    ready: VecDeque<Event>,
}

impl Session {
    pub async fn open(
        connection: Arc<Connection>,
        open: &Open,
        options: &ThreadOptions,
    ) -> Result<(Opened, Self), Error> {
        let (opened, messages) = connection.open_thread(open, options).await?;
        let session = Self {
            connection,
            messages,
            translator: Translator::new(&opened.thread_id),
            ready: VecDeque::new(),
        };
        Ok((opened, session))
    }

    /// The next event; after the last one, why there are no more. Cancel safe.
    pub async fn next(&mut self) -> Result<Event, ThreadEnd> {
        loop {
            if let Some(event) = self.ready.pop_front() {
                return Ok(event);
            }
            let message = self.messages.next().await?;
            self.translator.push(message, &mut self.ready);
            for left in self.translator.take_leftovers() {
                // Beside the events: the end of the turn must not wait for it.
                let connection = self.connection.clone();
                tokio::spawn(async move {
                    let stopped = connection.stop_terminals(&left.thread_id, &left.terminals);
                    if let Err(e) = stopped.await {
                        eprintln!("clerse-daemon: warn: codex: a stopped command may run on: {e}");
                    }
                });
            }
        }
    }
}
