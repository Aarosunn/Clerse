//! One chat on an ACP session: its messages, translated.

use super::connection::{AskNumber, Connection, Error, SessionEnd, SessionEvents};
use super::translate::{Event, Translator};
use super::wire::{Answer, Open, Opened, SessionOptions};
use std::collections::VecDeque;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Waker};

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
    /// It takes in all that has arrived, and looks now; the returned future looks again when the yes
    /// is written.
    pub fn answer(
        &mut self,
        connection: &Arc<Connection>,
        ask: AskNumber,
        answer: Answer,
    ) -> impl Future<Output = Result<(), Error>> + Send + use<> {
        self.take_what_is_there();
        let may = match (&answer, self.translator.may_allow(ask)) {
            (Answer::Allow, Some(may)) if !may.load(Ordering::SeqCst) => Err(Error::WrongAnswer),
            (Answer::Allow, None) => Err(Error::AskGone),
            (Answer::Allow, Some(may)) => Ok(may),
            (Answer::Deny | Answer::Choices(_), _) => Ok(Arc::new(AtomicBool::new(true))),
        };
        let (connection, session) = (connection.clone(), self.session_id().to_owned());
        async move { connection.answer(&session, ask, &answer, may?).await }
    }

    /// A change of what is asked about may still wait to be read.
    fn take_what_is_there(&mut self) {
        let mut now = Context::from_waker(Waker::noop());
        while let Poll::Ready(Ok(said)) = pin!(self.messages.next()).poll(&mut now) {
            self.translator.push(said, &mut self.ready);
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
