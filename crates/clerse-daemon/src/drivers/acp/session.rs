//! One chat on an ACP session: its messages, translated.

use super::connection::{AskNumber, Connection, Error, SessionEnd, SessionEvents};
use super::translate::{Event, Translator};
use super::wire::{Answer, Open, Opened, SessionOptions};
use std::collections::VecDeque;
use std::sync::Arc;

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

    /// Answers an ask of this chat, as [`Connection::answer`] does; `connection` is the one the
    /// chat was opened on. The only caller of that, because only the translator knows whether the
    /// user could see all that `Allow` allows: a tool call can say more, or change, after its ask.
    /// It looks now, and the returned future sends.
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
        let (connection, session) = (connection.clone(), self.session_id().to_owned());
        async move {
            may?;
            connection.answer(&session, ask, &answer).await
        }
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
