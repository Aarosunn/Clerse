//! A conversation with Codex, as the turn runner and the pool use one: a thread in the process that
//! all chats of its account share.
//!
//! Stop asks Codex to end the turn. If it does not, this chat gives its thread up, and Codex is asked
//! on; the reply says that the turn may still run. Only a Codex that did not even answer the request,
//! or that no other chat uses, is killed, with every chat in it.
//!
//! Nothing here waits for Codex but [`Session::next`]: a request runs in `work`, and its reply is
//! read there like any other word of Codex.
//!
//! What a thread may do comes from [`access`] and nowhere else.

use super::asks::{self, OurCall};
use super::connection::{AskNumber, Connection, Error, ThreadEnd};
use super::images::Images;
use super::left::{Left, Stop as Ending};
use super::session::Session as Thread;
use super::translate::{Failure, FailureKind, InputQuestion};
use super::wire::{Access, Answer, Input, TurnStart};
use crate::App;
use crate::control::permissions::{No, Say, Verdict};
use crate::drivers::event::{AskId, BackgroundLine, DriverEvent, End, TurnEnd};
use crate::drivers::{Gone, NotSent, Prompt, Purpose, Session, Setup, Stop, Users};
use crate::features::accounts::{self, Cli};
use crate::features::agent_tools::Given;
use crate::features::attachments::text_block;
use crate::features::spawned::Calls;
use clerse_protocol::{AttachmentKind, EndReason, PermissionMode};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Waker};
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout_at};

mod events;
mod open;
mod shells;
use events::agent_started;

/// How long a turn may take to end after a Stop: a little more than the request itself may take
/// ([`Limits::stop`]).
const STOP_LIMIT: Duration = Duration::from_secs(6);

/// How often Codex is asked what still runs in the background. It tells each end by itself: this is
/// for one that got lost, so that nothing is shown as running for ever.
const LOOK_EVERY: Duration = Duration::from_secs(5);

/// How long after a Stop: a command mostly ends at once, and says so.
const LOOK_AFTER_STOP: Duration = Duration::from_secs(3);

/// How long the end of a conversation waits for the end of what it left running.
const END_LIMIT: Duration = Duration::from_secs(10);

/// The one place that says what Codex may do without asking. Only the mode the user picked for the
/// chat gives more than reading.
fn access(purpose: &Purpose) -> Access {
    match purpose {
        Purpose::Chat {
            mode: PermissionMode::Auto,
        } => Access::Auto,
        Purpose::Chat {
            mode: PermissionMode::Bypass,
        } => Access::Bypass,
        Purpose::Aside | Purpose::Describe | Purpose::Question => Access::Aside,
    }
}

/// What a reply says whose turn was stopped and did not end. A client shows the first line.
const MAY_RUN: &str = "Codex did not confirm the Stop: this turn may still run and change files. \
    Clerse goes on asking it to stop";

/// Why a yes was not said.
const GONE: &str = "Codex no longer asked this";

/// The message that is a command: Codex compacts the conversation, in a turn of its own.
const COMPACT: &str = "/compact";

#[derive(Debug, PartialEq)]
enum Phase {
    /// Takes a message.
    Idle,
    /// A message is on its way.
    Starting,
    Running {
        turn_id: String,
    },
    /// Codex did not confirm a message: it may still run it, so nothing can be sent any more.
    Lost,
}

/// What came of a request.
enum Done {
    /// Of message number `n`: the turn's id. A compaction's comes only with its start.
    Started {
        n: u64,
        reply: Result<Option<String>, Error>,
    },
    /// With what did not go as it should.
    Answered(Option<String>),
    /// A yes that did not get there: [`DriverEvent::YesNotSaid`].
    NotSaid {
        ask: AskId,
        told_no: bool,
        why: String,
    },
    /// Of the Stop of message number `n`.
    Interrupted {
        n: u64,
        reply: Result<(), Error>,
    },
    /// Codex was asked to end the command of this call.
    EndAsked {
        id: String,
        reply: Result<(), Error>,
    },
    /// What still runs in the background of `thread`. `asked`: those that Codex had been asked to end
    /// before the look.
    Looked {
        thread: String,
        asked: Vec<String>,
        runs: Result<HashMap<String, String>, Error>,
    },
    Asked,
}

struct Asked {
    number: AskNumber,
    /// What a question asked; `None`: it is no question.
    questions: Option<Vec<InputQuestion>>,
    by_agent: bool,
}

pub(crate) struct CodexSession {
    app: Arc<App>,
    cli: Cli,
    /// `None` once the conversation is over. Dropping it stops what runs in the thread and refuses
    /// its asks.
    thread: Option<Thread>,
    thread_id: String,
    /// Where it works.
    folder: String,
    /// The model that answers, as far as we were told.
    model: Option<String>,
    phase: Phase,
    /// How many messages were sent: an old reply must not pass for the last one's.
    sent: u64,
    /// Codex said that the turn runs. Before that it refuses a Stop ("no active turn to interrupt"),
    /// although its reply to the message has named the turn already (recorded).
    begun: bool,
    /// The user stopped a turn that cannot be stopped yet: it is once it can.
    stop_wanted: bool,
    /// The user stopped the turn: no answer goes out before its end, and nobody is asked any more.
    /// Codex could act on an answer before it hears of the Stop.
    stopping: bool,
    /// Codex did not answer the Stop of this turn in time.
    deaf: bool,
    /// The asks without an answer.
    asks: HashMap<AskId, Asked>,
    /// The last message of the turn so far.
    said: String,
    /// Those of the running turn.
    images: Images,
    /// The commands that run on after their turn, by their calls.
    left: HashMap<String, Left>,
    /// When to ask Codex next which of them still run.
    look_at: Instant,
    /// It is being asked.
    looking: bool,
    /// Codex lists them. Not every version does.
    can_look: bool,
    /// The user sees this conversation, so what it leaves running is a shell of theirs. What a side
    /// question or a description leaves ends with it.
    is_chat: bool,
    /// What Codex said and nobody has taken yet.
    ready: VecDeque<DriverEvent>,
    gone: Option<Gone>,
    /// The conversation ended before its turn did, and the process goes on.
    may_run: bool,
    work: JoinSet<Done>,
    /// The chats hold the process: it ends with the last one of them.
    connection: Arc<Connection>,
    /// This chat is one of the process's.
    user: Users,
    /// Kept as long as the thread: with it goes its key.
    agent_tools: Option<Given>,
    /// The turn's calls of those that are not over.
    our_calls: Vec<OurCall>,
}

impl CodexSession {
    fn done(&mut self, done: Done) {
        match done {
            Done::Started { n, reply } if n == self.sent => self.replied(reply),
            Done::Answered(Some(warning)) => self.warn(warning),
            Done::NotSaid { ask, told_no, why } => {
                (self.ready).push_back(DriverEvent::YesNotSaid { ask, told_no, why });
            }
            Done::Interrupted { n, reply: Err(e) } if n == self.sent => {
                self.deaf |= matches!(e, Error::TimedOut { .. });
                self.warn(format!("Codex did not take a Stop: {e}"));
            }
            Done::EndAsked { id, reply } => self.end_asked(id, reply),
            Done::Looked {
                thread,
                asked,
                runs,
            } => self.looked(&thread, &asked, runs),
            Done::Started { .. }
            | Done::Answered(None)
            | Done::Interrupted { .. }
            | Done::Asked => {}
        }
    }

    /// What Codex answered to the last message.
    fn replied(&mut self, reply: Result<Option<String>, Error>) {
        match reply {
            Ok(Some(turn_id)) => self.started(turn_id),
            Ok(None) => {}
            Err(_) if self.phase != Phase::Starting => {} // it did start, and has said so
            // The thread says next why it is over.
            Err(Error::Closed(_)) => {}
            // It starts all the same; its start names it.
            Err(Error::BadReply { .. }) => {}
            // It may still run it, so this is no end of a turn that the user stopped: `kill` is next.
            Err(Error::TimedOut { .. }) if self.stopping => {}
            Err(Error::TimedOut { .. }) => {
                self.phase = Phase::Lost;
                self.fail(
                    EndReason::CliError,
                    "Codex did not confirm the message in time; it may still run it".into(),
                );
            }
            Err(e) => {
                self.phase = Phase::Idle;
                if let Some(thread) = &mut self.thread {
                    thread.not_sent();
                }
                let why = self.app.codex.explain(&self.cli.bin, &e);
                self.fail(EndReason::CliError, why);
            }
        }
    }

    /// The message became a turn. Said by the reply and by the turn itself, whichever is first.
    fn started(&mut self, id: String) {
        match &mut self.phase {
            Phase::Starting => {
                self.phase = Phase::Running { turn_id: id };
                let session_id = self.thread_id.clone();
                self.ready.push_back(DriverEvent::Opened { session_id });
                let model = self.model.clone();
                self.ready.extend(model.map(DriverEvent::Model));
            }
            Phase::Running { turn_id } if turn_id.is_empty() => *turn_id = id,
            Phase::Running { .. } | Phase::Idle | Phase::Lost => {}
        }
        if self.stop_wanted {
            self.stop();
        }
    }

    /// Asks Codex to end the running turn, as soon as it can be: it has begun, and has a name.
    fn stop(&mut self) {
        let turn = match &self.phase {
            Phase::Running { turn_id } if self.begun && !turn_id.is_empty() => turn_id.clone(),
            Phase::Starting | Phase::Running { .. } => {
                self.stop_wanted = true;
                return;
            }
            Phase::Idle | Phase::Lost => return, // its end is in `ready`
        };
        self.stop_wanted = false;
        let (n, thread) = (self.sent, self.thread_id.clone());
        let connection = self.connection.clone();
        self.work.spawn(async move {
            let reply = connection.interrupt(&thread, &turn).await;
            Done::Interrupted { n, reply }
        });
    }

    /// Ends a turn that Codex did not run.
    fn fail(&mut self, reason: EndReason, message: String) {
        self.images = Images::default();
        let end = End::Failed {
            reason,
            api_status: None,
            message: message.clone(),
        };
        self.finish(end, message);
    }

    /// The end of a turn that never ran.
    fn finish(&mut self, end: End, text: String) {
        self.ready.push_back(DriverEvent::TurnEnd(TurnEnd {
            text,
            end,
            session_id: None,
            usage: Value::Null,
            denied: 0,
            cost_turn: None,
            cost_session: None,
            context_follows: false,
            unsent: false,
        }));
    }

    fn warn(&mut self, text: String) {
        self.ready.push_back(DriverEvent::Warning(text));
    }

    /// The thread is over: `next` says so once all it said is taken.
    fn over(&mut self, end: ThreadEnd) {
        let (reason, message) = match end {
            ThreadEnd::Closed(exit) => {
                let why = (self.app.codex).explain(&self.cli.bin, &Error::Closed(exit));
                (EndReason::Crashed, why)
            }
            ThreadEnd::TooSlow => (
                EndReason::Internal,
                "Clerse read too slowly what Codex said".into(),
            ),
            ThreadEnd::Replaced => (
                EndReason::Internal,
                "this conversation was opened again elsewhere in Clerse".into(),
            ),
        };
        self.end(Gone { reason, message });
    }

    fn end(&mut self, gone: Gone) {
        if self.gone.is_none() {
            let runs = matches!(self.phase, Phase::Starting | Phase::Running { .. });
            self.may_run = runs && self.connection.ended().is_none();
            self.gone = Some(gone);
        }
        self.close_thread();
        self.agent_tools = None;
        if matches!(self.phase, Phase::Running { .. }) {
            // A Stop on its way must arrive: dropping the thread sends no second one.
            self.work.detach_all();
        }
        self.work = JoinSet::new();
        self.images = Images::default();
        self.asks.clear();
    }

    /// Gives the thread up, with all that runs in it. The process stays until that is ended.
    fn close_thread(&mut self) {
        if self.thread.take().is_some() {
            self.connection.outlive_commands(&self.thread_id);
        }
    }

    /// Reads what is there already.
    fn read_all(&mut self) {
        let mut now = Context::from_waker(Waker::noop());
        while self.gone.is_none() && pin!(self.read()).poll(&mut now).is_ready() {}
    }

    /// Reads what is there already. False: the thread is over, or something of it runs.
    fn free(&mut self) -> bool {
        self.read_all();
        self.gone.is_none()
            && self.phase == Phase::Idle
            && self.connection.ended().is_none()
            && !self.ready.contains(&DriverEvent::SelfTurn)
    }

    /// The bridge has said yes to `ask`, and nothing of it goes to Codex: `told_no`, or nothing at
    /// all. Said before what is in `ready`: that can be the same ask with another change.
    fn yes_not_said(&mut self, ask: AskId, told_no: bool, why: &str) {
        let why = why.to_owned();
        (self.ready).push_front(DriverEvent::YesNotSaid { ask, told_no, why });
    }
}

impl Session for CodexSession {
    async fn next(&mut self) -> Result<DriverEvent, Gone> {
        loop {
            if let Some(event) = self.ready.pop_front() {
                return Ok(event);
            }
            if let Some(gone) = &self.gone {
                return Err(gone.clone());
            }
            self.read().await;
        }
    }

    fn send(&mut self, prompt: &Prompt, setup: &Setup) -> Result<(), NotSent> {
        if !self.free() {
            return Err(NotSent);
        }
        // About the turn before. But what became of a yes, and of what runs in the background, still
        // has to be said.
        (self.ready).retain(|e| {
            matches!(
                e,
                DriverEvent::YesNotSaid { .. } | DriverEvent::Background(_)
            )
        });
        self.said.clear();
        (self.begun, self.stop_wanted, self.stopping, self.deaf) = (false, false, false, false);
        match Images::write(&self.app.data_dir, &prompt.attachments) {
            Ok(images) => self.images = images,
            Err(e) => {
                let why = format!("an image could not be handed to Codex: {e}; nothing was sent");
                self.fail(EndReason::Internal, why);
                return Ok(());
            }
        }
        if let Some(thread) = &mut self.thread {
            thread.sent();
        }
        self.sent += 1;
        self.phase = Phase::Starting;
        let (n, connection) = (self.sent, self.connection.clone());
        if prompt.text.trim() == COMPACT && prompt.attachments.is_empty() {
            let thread = self.thread_id.clone();
            self.work.spawn(async move {
                let reply = connection.compact(&thread).await.map(|()| None);
                Done::Started { n, reply }
            });
            return Ok(());
        }
        if setup.model.is_some() {
            self.model = setup.model.clone();
        }
        let turn = TurnStart {
            thread_id: self.thread_id.clone(),
            input: input(prompt, &self.images),
            model: setup.model.clone(),
            effort: setup.effort.clone(),
            access: None, // the thread has it, and `fits` keeps other modes out
        };
        self.work.spawn(async move {
            Done::Started {
                n,
                reply: connection.start_turn(&turn).await.map(Some),
            }
        });
        Ok(())
    }

    /// A yes goes out only if the user could see all it allows ([`Thread::answer`]), and only for
    /// what Codex asked: it cannot be told to do something else instead. A question gets what the
    /// user picked, or a no.
    fn answer(&mut self, verdict: Verdict) {
        let ask = verdict.ask();
        let open = self.asks.get(&ask).filter(|_| !self.stopping);
        let is_yes = verdict.is_yes();
        let (answer, words) = match (verdict.into_say(), open) {
            (Say::Allow { .. }, None) => {
                let stopped = "the turn was being stopped";
                let why = if self.stopping { stopped } else { GONE };
                return self.yes_not_said(ask, false, why);
            }
            (Say::Deny(_), None) => return,
            (Say::Allow { input }, Some(open)) => {
                let answer = match (&open.questions, input) {
                    (None, None) => Some(Answer::Allow),
                    (Some(questions), Some(input)) => asks::choices(questions, &input),
                    (None, Some(_)) | (Some(_), None) => None,
                };
                if answer.is_none() {
                    let why = "this is no answer to what Codex asked; it was told no";
                    self.yes_not_said(ask, true, why);
                }
                (answer.unwrap_or(Answer::Deny), None)
            }
            (Say::Deny(no), Some(open)) => {
                let questions = open.questions.as_deref().filter(|_| no == No::Away);
                match questions.and_then(asks::away) {
                    Some(answer) => (answer, None),
                    None => (Answer::Deny, asks::words(no, open.by_agent)),
                }
            }
        };
        self.reply(ask, answer, words, is_yes);
    }

    fn refuse(&mut self, ask: AskId, _why: &str) {
        if !self.stopping {
            // Codex has no field for a reason, and an aside gets no message but its question.
            self.reply(ask, Answer::Deny, None, false);
        }
    }

    fn interrupt(&mut self) -> Stop {
        self.stopping = true;
        self.stop();
        Stop::Asked(STOP_LIMIT)
    }

    /// Codex can end one command and no other. That it has ended, its own end says, or a look at
    /// Codex's list; if it has not, [`BackgroundLine::NotEnded`] says so.
    fn stop_task(&mut self, task: &str) {
        let Some(left) = self.left.get_mut(task).filter(|l| l.stop == Ending::No) else {
            return;
        };
        left.stop = Ending::Asking;
        let (id, thread) = (task.to_owned(), left.thread.clone());
        let connection = self.connection.clone();
        self.work.spawn(async move {
            let reply = connection.end_command(&thread, &id).await;
            Done::EndAsked { id, reply }
        });
    }

    /// Other chats have the same process, so each command is ended by itself, as a Stop on it does.
    async fn end_left(&mut self) -> Vec<BackgroundLine> {
        if self.thread.is_none() {
            return Vec::new(); // whoever closed it had them ended
        }
        let until = Instant::now() + END_LIMIT;
        // Those of a stopped turn are being ended already. One that could not be is a shell after that.
        let ended = self.connection.commands_ended(&self.thread_id);
        let _ = timeout_at(until, ended).await;
        self.read_all();
        for id in self.left.keys().cloned().collect::<Vec<_>>() {
            self.stop_task(&id);
        }
        while self.gone.is_none() && self.left.values().any(|l| l.stop != Ending::No) {
            if timeout_at(until, self.read()).await.is_err() {
                break;
            }
        }
        let background = |event: DriverEvent| match event {
            DriverEvent::Background(line) => Some(line),
            _ => None, // about a turn that is over
        };
        self.ready.drain(..).filter_map(background).collect()
    }

    fn leaves(&self) -> bool {
        let runs = !self.left.is_empty() || self.connection.is_stopping(&self.thread_id);
        self.gone.is_none() && runs
    }

    /// Ends only this conversation: others live in the same process. Giving the thread up stops its
    /// turn, also one that starts later. But a Codex that does not answer a Stop would not hear that
    /// either, and the turn could go on unseen: then the process has to end. So it does if no other
    /// chat uses it, because only that ends the turn for sure.
    fn kill(&mut self) {
        self.read_all(); // the turn's end can be there
        (self.ready).retain(|e| matches!(e, DriverEvent::YesNotSaid { .. }));
        let runs = matches!(self.phase, Phase::Starting | Phase::Running { .. });
        let alone = self.user.sessions(1) == 0;
        if self.gone.is_none() && runs && (self.deaf || alone) {
            self.phase = Phase::Lost;
            self.connection.kill(); // `next` says when it is dead
            return;
        }
        self.end(Gone {
            reason: EndReason::Crashed,
            message: "this Codex conversation was ended".into(),
        });
    }

    fn may_run(&self) -> Option<&'static str> {
        self.may_run.then_some(MAY_RUN)
    }

    /// Model and effort go with each message, but Codex keeps the last ones named: a chat that goes
    /// back to the default needs a new thread. The access is fixed when a thread opens.
    fn fits(was: &Setup, wanted: &Setup) -> bool {
        let default_again =
            |was: &Option<String>, now: &Option<String>| was.is_some() && now.is_none();
        was.cli == wanted.cli
            && was.cwd == wanted.cwd
            && was.purpose == wanted.purpose
            && was.agent_tools == wanted.agent_tools
            && !default_again(&was.model, &wanted.model)
            && !default_again(&was.effort, &wanted.effort)
    }

    fn pid(&self) -> Option<u32> {
        self.connection.pid()
    }

    fn users(&self) -> Option<Users> {
        Some(self.user.clone())
    }

    fn agent_calls(&self) -> Option<&Arc<Calls>> {
        self.agent_tools.as_ref()?.calls.as_ref()
    }
}

/// Dropped as it is, too: the user's commands must not lose their process before they are ended.
impl Drop for CodexSession {
    fn drop(&mut self) {
        self.close_thread();
    }
}

/// Why a turn failed, for the chat.
fn failure_text(app: &App, cli: &Cli, failure: &Failure) -> String {
    match failure.kind {
        FailureKind::SignedOut => {
            let line = accounts::sign_in_line(app, cli);
            format!("Codex is signed out. Run `{line}` in a terminal")
        }
        _ if failure.message.is_empty() => "Codex failed and did not say why".into(),
        _ => failure.message.clone(),
    }
}

/// The images first, then one text: the attachments, as Claude gets them, and the message.
fn input(prompt: &Prompt, images: &Images) -> Vec<Input> {
    let images = images.paths().iter().cloned();
    let texts = (prompt.attachments.iter()).filter(|a| a.kind != AttachmentKind::Image);
    let mut texts: Vec<_> = texts.map(text_block).collect();
    texts.push(prompt.text.clone());
    let text = texts.join("\n\n");
    (images.map(|path| Input::LocalImage { path }))
        .chain([Input::Text { text }])
        .collect()
}

#[cfg(test)]
mod tests;
