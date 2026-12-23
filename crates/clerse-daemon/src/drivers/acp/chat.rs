//! A conversation with Antigravity, as the turn runner and the pool use one: a session in the process
//! that all chats of its account share. Built like Codex's (`codex/chat.rs`), with less: agy has no
//! agents, no shells and no limits that we know of.
//!
//! Nothing here waits for agy but [`Session::next`]: a request runs in `work`, and its reply is read
//! there like any other word of agy.
//!
//! The mode is set, and read back, before every message ([`Connection::configure`]): a message never
//! goes to a session that may do more than the user picked.

use super::asks::present;
use super::command::Launch;
use super::connection::{AskNumber, Connection, Error, SessionEnd};
use super::session::Session as Conversation;
use super::shared::NAME;
use super::translate::{self, AskKind, Event, Failure, FailureKind, InputQuestion};
use super::wire::{
    ASK_MODE, Access, Answer, Input, Open, SessionOptions, Settings, is_session_gone, is_signed_out,
};
use crate::App;
use crate::control::permissions::{Say, Verdict};
use crate::drivers::codex::asks::{choices, words};
use crate::drivers::event::{AskId, ContextNow, DriverEvent, End, ToolEnd, ToolStart, TurnEnd};
use crate::drivers::rpc::event::usage;
use crate::drivers::{Gone, NotSent, Origin, Prompt, Purpose, Session, Setup, Stop, Users};
use crate::features::accounts::{self, Cli};
use crate::features::attachments::text_block;
use clerse_protocol::{AttachmentKind, EndReason, PermissionMode, ToolKind};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Waker};
use std::time::Duration;
use tokio::task::JoinSet;

/// How long a turn may take to end after a Stop: a little more than the request itself may take.
const STOP_LIMIT: Duration = Duration::from_secs(6);
/// Why a yes was not said.
const GONE: &str = "Antigravity no longer asked this";
/// Where the conversation goes on, for a turn whose messages have no ids.
const AT_THE_END: &str = "end";

/// The one place that says what agy may do without asking. There is no Bypass: agy has it only as a
/// flag of the whole process, which we never pass, so a chat in that mode is refused.
fn access(purpose: &Purpose) -> Option<Access> {
    match purpose {
        Purpose::Chat {
            mode: PermissionMode::Auto,
        } => Some(Access::Auto),
        Purpose::Chat {
            mode: PermissionMode::Bypass,
        }
        | Purpose::Aside
        | Purpose::Describe
        | Purpose::Question => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    /// Takes a message.
    Idle,
    /// A message is on its way.
    Starting,
    Running,
}

/// What came of a request.
enum Done {
    /// The settings a message went out with, or why it did not.
    Sent(Result<Settings, Error>),
    /// With what did not go as it should.
    Answered(Option<String>),
    /// A yes that did not get there: [`DriverEvent::YesNotSaid`].
    NotSaid {
        ask: AskId,
        told_no: bool,
        why: String,
    },
    /// Of the Stop of message number `n`.
    Interrupted { n: u64, reply: Result<(), Error> },
}

struct Asked {
    number: AskNumber,
    /// What a question asked; `None`: it is no question.
    questions: Option<Vec<InputQuestion>>,
}

pub(crate) struct AcpSession {
    app: Arc<App>,
    cli: Cli,
    launch: Launch,
    access: Access,
    cwd: PathBuf,
    /// `None` once the conversation is over. Dropping it stops its turn and refuses its asks.
    conversation: Option<Conversation>,
    session_id: String,
    /// As agy last reported them.
    settings: Settings,
    /// The model and effort it came with, for a message that names none after one that did.
    default: (Option<String>, Option<String>),
    effort_named: bool,
    phase: Phase,
    /// How many messages were sent.
    sent: u64,
    /// Nothing was sent since it was opened, or resumed (true).
    fresh: Option<bool>,
    /// The user stopped a message that is still on its way: it is stopped once it is there.
    stop_wanted: bool,
    /// The user stopped the turn: no answer goes out before its end, and nobody is asked any more.
    stopping: bool,
    /// agy did not answer the Stop of this turn in time.
    deaf: bool,
    /// The asks without an answer.
    asks: HashMap<AskId, Asked>,
    /// How many rows about its mode it has made: each has an id of its own.
    mode_rows: usize,
    /// The turn has something that only a model does: tokens, a thought, a tool, a question.
    worked: bool,
    /// Its message is one of agy's own commands, or looks like one.
    is_command: bool,
    /// The last message of the turn so far.
    said: String,
    /// Where a later message can go on.
    resume_at: Option<String>,
    /// What agy said and nobody has taken yet.
    ready: VecDeque<DriverEvent>,
    gone: Option<Gone>,
    work: JoinSet<Done>,
    /// The chats hold the process: it ends with the last one of them.
    connection: Arc<Connection>,
    /// This chat is one of the process's.
    user: Users,
}

pub(super) fn launch(app: &App, cli: &Cli) -> Launch {
    let mut launch = Launch::new(&cli.bin, &app.data_dir);
    launch.home = cli.config_dir.clone();
    launch
}

impl AcpSession {
    pub(crate) async fn open(app: &Arc<App>, setup: &Setup, origin: &Origin) -> Result<Self, Gone> {
        let cli = &setup.cli;
        let Some(access) = access(&setup.purpose) else {
            return Err(Gone {
                reason: EndReason::CliError,
                message: format!("{NAME} cannot be used for this: nothing was sent"),
            });
        };
        let launch = launch(app, cli);
        let failed = |e: Error| Gone {
            reason: match e {
                Error::Spawn(_) => EndReason::SpawnFailed,
                Error::Closed(_) => EndReason::Crashed,
                _ if is_signed_out(&e) => EndReason::Auth,
                _ => EndReason::CliError,
            },
            message: explain(app, cli, &launch, &e),
        };
        let connection = (app.agy.get(&launch).await).map_err(failed)?;
        let mut session = Self {
            app: app.clone(),
            cli: cli.clone(),
            launch: launch.clone(),
            access,
            cwd: setup.cwd.clone(),
            conversation: None,
            session_id: String::new(),
            settings: Settings::default(),
            default: (None, None),
            effort_named: false,
            phase: Phase::Idle,
            sent: 0,
            fresh: Some(matches!(origin, Origin::Fork { .. })),
            stop_wanted: false,
            stopping: false,
            deaf: false,
            asks: HashMap::new(),
            mode_rows: 0,
            worked: false,
            is_command: false,
            said: String::new(),
            resume_at: None,
            ready: VecDeque::new(),
            gone: None,
            work: JoinSet::new(),
            user: connection.users.clone(),
            connection,
        };
        let open = match origin {
            Origin::New => Open::New,
            // The session itself, not a copy: the caller has seen that nothing came after.
            Origin::Fork { session_id, .. } => Open::Resume {
                session_id: session_id.clone(),
            },
        };
        if let Open::Resume { session_id } = &open {
            if !session.connection.agent().resume {
                session.lost(format!("this version of {NAME} cannot go on with a chat"));
                return Ok(session);
            }
            if session.connection.has_open(session_id) {
                session.lost("another chat goes on with this conversation".into());
                return Ok(session);
            }
        }
        // Without a model: the reply then says which one is the default.
        let options = session.options(None, None);
        match Conversation::open(&session.connection, &open, &options).await {
            Ok((opened, conversation)) => {
                app.agy.heard(&launch, &opened.settings);
                session.default = (
                    opened.settings.model.clone(),
                    opened.settings.effort.clone(),
                );
                session.session_id = opened.session_id;
                session.settings = opened.settings;
                session.conversation = Some(conversation);
            }
            // Whatever the reason, the history is ours.
            Err(e)
                if is_session_gone(&e)
                    || matches!(
                        &e,
                        Error::Refused {
                            method: "session/resume",
                            ..
                        }
                    ) && !is_signed_out(&e) =>
            {
                let why = app.agy.explain(&launch, &e);
                session.lost(why);
            }
            Err(e) => return Err(failed(e)),
        }
        Ok(session)
    }

    fn options(&self, model: Option<String>, effort: Option<String>) -> SessionOptions {
        SessionOptions {
            cwd: self.cwd.clone(),
            model,
            effort,
            access: self.access,
            mcp_servers: Vec::new(),
        }
    }

    /// The old conversation cannot go on, and nothing was sent: the turn runner then sends the
    /// history as text to a new one, once.
    fn lost(&mut self, why: String) {
        self.finish(End::SessionGone, why.clone());
        self.end(EndReason::CliError, why);
    }

    /// Takes in one thing: a reply, or a word of the session. Cancel safe.
    async fn read(&mut self) {
        let Some(conversation) = &mut self.conversation else {
            return;
        };
        tokio::select! {
            // What came of a message before what agy says to it.
            biased;
            Some(done) = self.work.join_next() => {
                // Err: only `kill` ends one early.
                if let Ok(done) = done {
                    self.done(done);
                }
            }
            said = conversation.next() => match said {
                Ok(event) => self.tell(event),
                Err(end) => self.over(end),
            },
        }
    }

    fn done(&mut self, done: Done) {
        match done {
            Done::Sent(Ok(settings)) => {
                self.app.agy.heard(&self.launch, &settings);
                let model = settings.model.clone();
                self.settings = settings;
                self.started();
                if self.phase == Phase::Running {
                    // One that asks is said by the account (`Account::auto_asks`).
                    let mode = self.settings.mode.clone().filter(|m| m != ASK_MODE);
                    if let Some(mode) = mode {
                        self.say_stricter(&mode);
                    }
                    self.ready.extend(model.map(DriverEvent::Model));
                }
            }
            // The session says next why it is over.
            Done::Sent(Err(Error::Closed(_))) => {}
            Done::Sent(Err(e)) => {
                let why = explain(&self.app, &self.cli, &self.launch, &e);
                let reason = match is_signed_out(&e) {
                    true => EndReason::Auth,
                    false => EndReason::CliError,
                };
                self.fail(reason, why.clone());
                // Its mode is not known any more.
                self.end(reason, why);
            }
            Done::Answered(Some(warning)) => self.warn(warning),
            Done::NotSaid { ask, told_no, why } => {
                (self.ready).push_back(DriverEvent::YesNotSaid { ask, told_no, why });
            }
            Done::Interrupted { n, reply: Err(e) } if n == self.sent => {
                self.deaf |= matches!(e, Error::TimedOut { .. });
                self.warn(format!("{NAME} did not take a Stop: {}", e.text(NAME)));
            }
            Done::Answered(None) | Done::Interrupted { .. } => {}
        }
    }

    /// The turn runs. Said when the message is out and by the turn itself, whichever is first.
    fn started(&mut self) {
        if self.phase != Phase::Starting {
            return;
        }
        self.phase = Phase::Running;
        let session_id = self.session_id.clone();
        self.ready.push_back(DriverEvent::Opened { session_id });
        if self.stop_wanted {
            self.stop();
        }
    }

    /// Asks agy to end the running turn, as soon as there is one.
    fn stop(&mut self) {
        self.stop_wanted = self.phase == Phase::Starting;
        if self.phase != Phase::Running {
            return;
        }
        let (n, session) = (self.sent, self.session_id.clone());
        let connection = self.connection.clone();
        self.work.spawn(async move {
            let reply = connection.interrupt(&session).await;
            Done::Interrupted { n, reply }
        });
    }

    /// Ends a turn that agy did not run to its end.
    fn fail(&mut self, reason: EndReason, message: String) {
        let end = End::Failed {
            reason,
            api_status: None,
            message: message.clone(),
        };
        self.finish(end, message);
    }

    fn finish(&mut self, end: End, text: String) {
        self.turn_over(end, text, Value::Null);
    }

    fn turn_over(&mut self, end: End, text: String, usage: Value) {
        self.phase = Phase::Idle;
        self.asks.clear();
        let session_id = Some(self.session_id.clone()).filter(|id| !id.is_empty());
        self.ready.push_back(DriverEvent::TurnEnd(TurnEnd {
            text,
            end,
            session_id,
            usage,
            denied: 0,
            cost_turn: None,
            cost_session: None,
            context_follows: false,
            unsent: false,
        }));
    }

    /// The turn works in a mode of agy's that is stricter than Auto, which the pill still names: a row in
    /// the reply says so. Before the next message Auto is set again.
    fn say_stricter(&mut self, mode: &str) {
        let means = match mode {
            ASK_MODE => "it asks before every edit and command",
            "plan" => "it only plans, and changes nothing",
            _ => return,
        };
        if self.phase != Phase::Running {
            return;
        }
        self.mode_rows += 1;
        let id = format!("clerse-mode-{}", self.mode_rows);
        self.ready.push_back(DriverEvent::BlockEnd);
        self.ready.push_back(DriverEvent::ToolStart(ToolStart {
            id: id.clone(),
            name: format!("{NAME}\u{2019}s mode {mode}, not auto"),
            kind: ToolKind::Other,
            input: json!({ "mode": mode, "means": means }),
        }));
        self.ready.push_back(DriverEvent::ToolEnd(ToolEnd {
            stopped: None,
            id,
            output: format!("{NAME} went into its mode \u{201c}{mode}\u{201d} by itself: {means}."),
            is_error: false,
            files: Vec::new(),
        }));
    }

    fn warn(&mut self, text: String) {
        self.ready.push_back(DriverEvent::Warning(text));
    }

    /// The session is over: `next` says so once all it said is taken.
    fn over(&mut self, end: SessionEnd) {
        let (reason, message) = match end {
            SessionEnd::Closed(exit) => (
                EndReason::Crashed,
                self.app.agy.explain(&self.launch, &Error::Closed(exit)),
            ),
            SessionEnd::TooSlow => (
                EndReason::Internal,
                format!("Clerse read too slowly what {NAME} said"),
            ),
            SessionEnd::Replaced => (
                EndReason::Internal,
                "this conversation was opened again elsewhere in Clerse".into(),
            ),
        };
        self.end(reason, message);
    }

    fn end(&mut self, reason: EndReason, message: String) {
        self.gone.get_or_insert(Gone { reason, message });
        // Its turn is stopped with it, and its asks are refused.
        self.conversation = None;
        self.work = JoinSet::new();
        self.asks.clear();
    }

    /// Reads what is there already. False: the conversation is over, or something of it runs.
    fn free(&mut self) -> bool {
        let mut now = Context::from_waker(Waker::noop());
        while self.gone.is_none() && pin!(self.read()).poll(&mut now).is_ready() {}
        self.gone.is_none()
            && self.phase == Phase::Idle
            && self.connection.ended().is_none()
            && !self.ready.contains(&DriverEvent::SelfTurn)
    }

    /// Tells the daemon what agy did.
    fn tell(&mut self, event: Event) {
        self.worked |= matches!(
            event,
            Event::Thinking(_) | Event::ToolStart(_) | Event::Ask(_) | Event::Plan(_)
        );
        let event = match event {
            Event::TurnStart { .. } => return self.started(),
            // A late word of the turn before: the next one is on its way, and nothing else runs.
            Event::SelfTurn if self.phase == Phase::Starting => return,
            Event::SelfTurn => DriverEvent::SelfTurn,
            Event::TextStart => {
                self.said.clear();
                DriverEvent::TextStart
            }
            Event::Text(text) => {
                self.said.push_str(&text);
                DriverEvent::Text(text)
            }
            Event::Thinking(text) => DriverEvent::Thinking(text),
            Event::BlockEnd => DriverEvent::BlockEnd,
            Event::ToolStart(tool) => DriverEvent::ToolStart(ToolStart {
                id: tool.id,
                name: tool.name,
                kind: tool.kind,
                input: tool.input,
            }),
            Event::ToolOutput { id, text } => DriverEvent::ToolOutput { id, text },
            Event::ToolEnd(tool) => {
                let (output, is_error) = tool.result();
                DriverEvent::ToolEnd(ToolEnd {
                    stopped: tool.stopped(),
                    id: tool.id,
                    output,
                    is_error,
                    files: tool.files,
                })
            }
            Event::Ask(ask) => return self.ask(ask),
            Event::AskGone(number) => {
                let open = self.asks.iter().find(|(_, open)| open.number == number);
                let Some((&id, _)) = open else {
                    return; // it was answered
                };
                self.asks.remove(&id);
                DriverEvent::AskGone(id)
            }
            Event::Context {
                used,
                max: Some(max),
            } => DriverEvent::Context(Some(ContextNow {
                used,
                max,
                raw: json!({ "totalTokens": used, "maxTokens": max }),
            })),
            Event::Model(model) => {
                self.settings.model = Some(model.clone());
                DriverEvent::Model(model)
            }
            Event::Mode(mode) => return self.mode(mode),
            Event::Warning(text) => DriverEvent::Warning(text),
            Event::Retrying(failure) => {
                DriverEvent::Warning(format!("{NAME} tries again: {}", failure.message))
            }
            Event::ResumeAt(at) => {
                self.resume_at = Some(at);
                return;
            }
            Event::TurnEnd { end, tokens, .. } => {
                self.worked |= tokens.is_some();
                return self.turn_end(end, tokens.map(usage).unwrap_or_default());
            }
            // Not shown (capabilities: no plan, no commands), or nothing that agy says.
            Event::Plan(_)
            | Event::Commands(_)
            | Event::Context { max: None, .. }
            | Event::OtherRights(_)
            | Event::StillRunning { .. }
            | Event::OthersEnded(_)
            | Event::LeftRunning { .. }
            | Event::LeftOutput { .. }
            | Event::LeftEnded { .. }
            | Event::Child { .. } => return,
        };
        self.ready.push_back(event);
    }

    /// agy went into another mode by itself. One that may do more than the user picked ends the
    /// conversation, and with it the turn; the next message opens it again, in the right one.
    fn mode(&mut self, mode: String) {
        if self.access.covers(&mode) {
            if self.settings.mode.as_ref() != Some(&mode) {
                self.say_stricter(&mode);
            }
            self.settings.mode = Some(mode);
            return;
        }
        let why = format!("{NAME} went into its mode {mode:?}, which was not picked: stopped");
        if self.phase != Phase::Idle {
            self.fail(EndReason::CliError, why.clone());
        }
        self.end(EndReason::CliError, why);
    }

    fn ask(&mut self, ask: translate::Ask) {
        if self.stopping {
            return; // refused at the turn's end
        }
        let id = AskId::next();
        let questions = match &ask.what {
            AskKind::Question(questions) => Some(questions.clone()),
            _ => None,
        };
        let number = ask.id;
        self.asks.insert(id, Asked { number, questions });
        let folder = self.cwd.to_string_lossy();
        (self.ready).push_back(DriverEvent::Ask(present(id, ask, &folder)));
    }

    fn turn_end(&mut self, end: translate::TurnEnd, usage: Value) {
        if self.phase == Phase::Idle {
            return; // one that was given up
        }
        let at = (self.resume_at.take()).unwrap_or_else(|| AT_THE_END.into());
        let mut text = std::mem::take(&mut self.said);
        let end = match end {
            translate::TurnEnd::Completed if self.nobody_answered() => {
                translate::TurnEnd::Failed(Failure {
                    kind: FailureKind::Other,
                    message: text.trim().into(),
                })
            }
            end => end,
        };
        let end = match end {
            translate::TurnEnd::Completed => {
                self.ready.push_back(DriverEvent::ResumeAt(at));
                End::Completed
            }
            translate::TurnEnd::Interrupted => End::Interrupted,
            translate::TurnEnd::Failed(failure) => {
                text = match failure.kind {
                    FailureKind::SignedOut => signed_out(&self.app, &self.cli),
                    _ if failure.message.is_empty() => format!("{NAME} failed and did not say why"),
                    _ => failure.message,
                };
                End::Failed {
                    reason: failure.kind.end_reason(),
                    api_status: None,
                    message: text.clone(),
                }
            }
        };
        self.turn_over(end, text, usage);
    }

    /// Was the turn that ends no model's answer? Recorded: with the quota used up agy says so in a
    /// message like any other, and ends the turn as if it were complete. Not judged by the words: a turn
    /// that a model has answered has its tokens counted. One of agy's own commands (`/usage`) can end
    /// without a model too and be right, so after one what agy said stays a reply, whatever it is.
    fn nobody_answered(&self) -> bool {
        self.connection.agent().counts_turns && !self.worked && !self.is_command
    }

    /// Tells agy the answer to an ask. It waits until it hears something: if it cannot take a yes,
    /// it is told no, and a yes is never tried again.
    ///
    /// `words` go first, as a message into the turn that waits: after the no it could be over.
    fn reply(&mut self, ask: AskId, answer: Answer, words: Option<String>) {
        let (Some(asked), Some(conversation)) = (self.asks.remove(&ask), &mut self.conversation)
        else {
            return;
        };
        let mut say = |answer| conversation.answer(&self.connection, asked.number, answer);
        let (is_no, no) = (answer == Answer::Deny, say(Answer::Deny));
        let said = say(answer);
        let (connection, session) = (self.connection.clone(), self.session_id.clone());
        self.work.spawn(async move {
            let is_over = |e: &Error| matches!(e, Error::AskGone | Error::Closed(_));
            if is_no {
                let unheard = match words {
                    Some(text) => connection.steer(&session, &[Input::Text(text)]).await.err(),
                    None => None,
                };
                return Done::Answered(match (no.await, unheard) {
                    (Err(e), _) if !is_over(&e) => {
                        Some(format!("{NAME} could not take a no: {}", e.text(NAME)))
                    }
                    (Ok(()), Some(e)) => Some(format!(
                        "{NAME} did not hear why the user said no: {}",
                        e.text(NAME)
                    )),
                    _ => None,
                });
            }
            let (told_no, why) = match said.await {
                Ok(()) => return Done::Answered(None),
                Err(e) if is_over(&e) => (false, GONE.to_owned()),
                // The ask is still open.
                Err(e) => match no.await {
                    Ok(()) => (
                        true,
                        format!("{NAME} could not take the yes; it was told no: {e}"),
                    ),
                    Err(_) => (false, GONE.to_owned()),
                },
            };
            Done::NotSaid { ask, told_no, why }
        });
    }

    /// The bridge has said yes to `ask`, and agy does not hear it.
    fn yes_not_said(&mut self, ask: AskId, told_no: bool, why: &str) {
        let why = why.to_owned();
        (self.ready).push_front(DriverEvent::YesNotSaid { ask, told_no, why });
    }
}

impl Session for AcpSession {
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
            // It said something before it was asked anything. A new session has nothing that could still
            // run; in one that was resumed something may, so the history goes to a new one, once.
            if self.gone.is_some() || self.connection.ended().is_some() {
                return Err(NotSent);
            }
            match self.fresh {
                Some(false) => {}
                Some(true) => {
                    self.ready.clear();
                    self.lost("something still runs in this conversation".into());
                    return Err(NotSent);
                }
                None => return Err(NotSent),
            }
        }
        self.fresh = None;
        // About the turn before. But what became of a yes still has to be said.
        (self.ready).retain(|e| matches!(e, DriverEvent::YesNotSaid { .. }));
        self.said.clear();
        self.resume_at = None;
        (self.stop_wanted, self.stopping, self.deaf) = (false, false, false);
        self.phase = Phase::Starting;
        self.sent += 1;
        // The session keeps the last ones named, so a message that names none names the first ones.
        let (model, effort) = self.default.clone();
        self.effort_named |= setup.effort.is_some();
        let effort = effort.filter(|_| self.effort_named);
        let options = self.options(
            setup.model.clone().or(model),
            setup.effort.clone().or(effort),
        );
        let (connection, session) = (self.connection.clone(), self.session_id.clone());
        let text = text(prompt);
        (self.worked, self.is_command) = (false, text.starts_with('/'));
        let (now, input) = (self.settings.clone(), [Input::Text(text)]);
        self.work.spawn(async move {
            let sent = async {
                let now = connection.configure(&session, now, &options).await?;
                connection.prompt(&session, &input).await?;
                Ok(now)
            };
            Done::Sent(sent.await)
        });
        Ok(())
    }

    /// A yes goes out only if the user could see all it allows ([`Conversation::answer`]), and only
    /// for that one call.
    fn answer(&mut self, verdict: Verdict) {
        let ask = verdict.ask();
        let open = self.asks.get(&ask).filter(|_| !self.stopping);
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
                    (Some(questions), Some(input)) => choices(questions, &input),
                    (None, Some(_)) | (Some(_), None) => None,
                };
                if answer.is_none() {
                    let why = "this is no answer to what Antigravity asked; it was told no";
                    self.yes_not_said(ask, true, why);
                }
                (answer.unwrap_or(Answer::Deny), None)
            }
            (Say::Deny(no), Some(_)) => (Answer::Deny, words(no, false)),
        };
        self.reply(ask, answer, words);
    }

    fn refuse(&mut self, ask: AskId, _why: &str) {
        if !self.stopping {
            self.reply(ask, Answer::Deny, None); // it has no field for a reason
        }
    }

    fn interrupt(&mut self) -> Stop {
        self.stopping = true;
        self.stop();
        Stop::Asked(STOP_LIMIT)
    }

    /// Nothing of agy is told to run in the background.
    fn stop_task(&mut self, _task: &str) {}

    /// Ends only this conversation: others live in the same process. But an agy that does not answer
    /// a Stop would not hear that either: then the process has to end.
    fn kill(&mut self) {
        self.ready.clear();
        if self.deaf && self.gone.is_none() {
            self.connection.kill(); // `next` says when it is dead
            return;
        }
        let why = format!("this {NAME} conversation was ended");
        self.end(EndReason::Crashed, why);
    }

    /// Model and effort are set before each message.
    fn fits(was: &Setup, wanted: &Setup) -> bool {
        was.cli == wanted.cli && was.cwd == wanted.cwd && was.purpose == wanted.purpose
    }

    fn pid(&self) -> Option<u32> {
        self.connection.pid()
    }

    fn users(&self) -> Option<Users> {
        Some(self.user.clone())
    }
}

/// `error` in words, for the chat.
pub(super) fn explain(app: &App, cli: &Cli, launch: &Launch, error: &Error) -> String {
    match is_signed_out(error) {
        true => signed_out(app, cli),
        false => app.agy.explain(launch, error),
    }
}

fn signed_out(app: &App, cli: &Cli) -> String {
    let run = accounts::sign_in_line(app, cli);
    format!("{NAME} is signed out. Run `{run}` in a terminal and sign in there")
}

/// One text: the attachments, as Claude gets them, and the message. The daemon has refused images.
fn text(prompt: &Prompt) -> String {
    let texts = (prompt.attachments.iter()).filter(|a| a.kind != AttachmentKind::Image);
    let mut texts: Vec<_> = texts.map(text_block).collect();
    texts.push(prompt.text.clone());
    texts.join("\n\n")
}
