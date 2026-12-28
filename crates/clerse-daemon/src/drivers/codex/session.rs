use super::connection::{AskNumber, Connection, Error, Message, ThreadEnd, ThreadEvents};
use super::translate::{Event, Translator};
use super::wire::{Answer, Granted, Item, Open, Opened, ThreadEvent, ThreadOptions};
use std::collections::VecDeque;
use std::sync::Arc;

pub(super) struct Session {
    messages: ThreadEvents,
    granted: Granted,
    translator: Translator,
    ready: VecDeque<Event>,
    pub(super) knows_rules: Option<Arc<str>>,
}

impl Session {
    pub(super) async fn open(
        connection: &Connection,
        open: &Open,
        options: &ThreadOptions,
    ) -> Result<(Opened, Self), Error> {
        let (opened, messages) = connection.open_thread(open, options).await?;
        Ok((opened, Self::new(messages, Granted::of(options))))
    }

    pub(super) fn new(messages: ThreadEvents, granted: Granted) -> Self {
        Self {
            translator: Translator::new(messages.thread_id()),
            messages,
            granted,
            ready: VecDeque::new(),
            knows_rules: None,
        }
    }

    pub(super) fn thread_id(&self) -> &str {
        self.messages.thread_id()
    }

    pub(super) fn answer(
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

    pub(super) fn sent(&mut self) {
        self.translator.sent(true);
    }

    pub(super) fn not_sent(&mut self) {
        self.translator.sent(false);
    }

    pub(super) async fn next(&mut self) -> Result<Event, ThreadEnd> {
        loop {
            if let Some(event) = self.ready.pop_front() {
                return Ok(event);
            }
            let message = self.messages.next().await?;
            if message.thread_id == self.thread_id() && is_compaction(&message.message) {
                self.knows_rules = None;
            }
            if let Message::Event(ThreadEvent::Settings(settings)) = &message.message {
                let by_agent = message.thread_id != self.thread_id();
                let differs = self.granted.differs(settings, by_agent);
                if !differs.is_empty() {
                    return Ok(Event::OtherRights(differs));
                }
                continue;
            }
            self.translator.push(message, &mut self.ready);
        }
    }
}

fn is_compaction(message: &Message) -> bool {
    matches!(
        message,
        Message::Event(
            ThreadEvent::ItemStarted(Item::ContextCompaction { .. })
                | ThreadEvent::ItemCompleted(Item::ContextCompaction { .. })
        )
    )
}
