//! A conversation with Codex, as the turn runner and the pool use one: a thread in the process that
//! all chats of its account share.
//!
//! Stop asks Codex to end the turn. If it does not, this chat gives its thread up; only a Codex that
//! did not even answer the request is killed, with every chat in it.
//!
//! Nothing here waits for Codex but [`Session::next`]: a request runs in `work`, and its reply is
//! read there like any other word of Codex.
//!
//! What a thread may do comes from [`access`] and nowhere else.

use super::asks::{self, OurCall};
use super::command::{Launch, path_text};
use super::connection::{AskNumber, Connection, Error, Limits, ThreadEnd};
use super::images::{self, Images};
use super::left::{Left, Stop as Ending};
use super::session::Session as Thread;
use super::translate::{
    self, AskKind, Event, Failure, FailureKind, InputQuestion, Status, ToolOutcome, usage,
};
use super::wire::{Access, Answer, Input, Open, PlanStep as Step, ThreadOptions, TurnStart};
use crate::App;
use crate::control::permissions::{Say, Verdict};
use crate::drivers::event::{
    AgentLine, AskId, BackgroundLine, ContextNow, DriverEvent, End, PlanStep, Said,
    SubagentToolResultLine, SubagentToolUseLine, TaskStartedLine, ToolEnd, ToolStart, TurnEnd,
};
use crate::drivers::{Gone, NotSent, Origin, Prompt, Purpose, Session, Setup, Stop, Users};
use crate::features::accounts::{self, Cli};
use crate::features::agent_tools::{self, Given};
use crate::features::attachments::text_block;
use crate::features::spawned::Calls;
use clerse_protocol::{
    AttachmentKind, EndReason, PermissionMode, ShellStatus, TaskStatus, ToolKind,
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Waker};
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until, timeout_at};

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
    Interrupted(Result<(), Error>),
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
    /// The user stopped a turn whose id is not known yet: it is stopped once it is.
    stop_wanted: bool,
    /// The user stopped the turn: no answer goes out before its end, and nobody is asked any more.
    /// Codex could act on an answer before it hears of the Stop.
    stopping: bool,
    /// Codex did not answer a Stop in time.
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
    pub(crate) async fn open(app: &Arc<App>, setup: &Setup, origin: &Origin) -> Result<Self, Gone> {
        let cli = &setup.cli;
        // A neutral folder: Codex would read the settings of a project there.
        let mut launch = Launch::new(&cli.bin, &app.data_dir);
        launch.home = cli.config_dir.clone();
        // Codex does not save the thread of a side question: no list of its own shows it.
        let ephemeral = !matches!(setup.purpose, Purpose::Chat { .. });
        let open = match origin {
            Origin::New => Open::New { ephemeral },
            Origin::Fork { session_id, at } => Open::Fork {
                thread_id: session_id.clone(),
                last_turn_id: at.clone(),
                ephemeral,
            },
        };
        // A side question has no MCP server at all (`turn_tools_off`), so not ours either.
        let agent_tools = (!ephemeral)
            .then(|| agent_tools::give(app, setup))
            .flatten();
        let options = ThreadOptions {
            cwd: setup.cwd.clone(),
            model: setup.model.clone(),
            effort: setup.effort.clone(),
            access: access(&setup.purpose),
            config: agent_tools.as_ref().map(tools_config).unwrap_or_default(),
        };
        let connection = (app.codex.get(&launch, Limits::default()).await)
            .map_err(|e| not_open(app, cli, &e))?;
        let mut session = Self::open_in(app, setup, origin, connection, &open, &options).await?;
        if session.thread.is_none() {
            return Ok(session); // the old conversation is lost
        }
        session.agent_tools = agent_tools;
        let (app, connection) = (app.clone(), session.connection.clone());
        session.work.spawn(async move {
            app.codex.learn_models(&launch, &connection).await;
            Done::Asked
        });
        Ok(session)
    }

    /// The chat in the process of `connection`.
    async fn open_in(
        app: &Arc<App>,
        setup: &Setup,
        origin: &Origin,
        connection: Arc<Connection>,
        open: &Open,
        options: &ThreadOptions,
    ) -> Result<Self, Gone> {
        let cli = &setup.cli;
        let failed = |e: Error| not_open(app, cli, &e);
        // It counts from here on: with idle chats only, the process could lose them to the budget.
        let _user = connection.users.clone();
        if let Origin::Fork { at: None, .. } = origin {
            // The whole thread could hold turns that came after the one this chat goes on from.
            let why = "it is not known where in the Codex conversation this chat goes on";
            return Ok(Self::lost(app, setup, connection, why.into()));
        }
        let (opened, thread) = match Thread::open(&connection, open, options).await {
            Ok(open) => open,
            // E.g. "no rollout found for thread id ...". Whatever the reason, the history is ours.
            Err(e) if refused_fork(&e) => {
                let why = app.codex.explain(&cli.bin, &e);
                return Ok(Self::lost(app, setup, connection, why));
            }
            Err(e) => return Err(failed(e)),
        };
        // `open` has compared it. Once more here, where the chat's mode is known: nothing is ever
        // sent to a thread that may do something else than the user picked.
        if opened.access != Some(options.access) {
            return Err(failed(Error::OtherRights(vec![
                "they are not known".into(),
            ])));
        }
        Ok(Self::new(
            app,
            setup,
            connection,
            Some(thread),
            opened.model,
        ))
    }

    /// A session that is over before it began, and says that the old conversation cannot go on: the
    /// turn runner then sends the history as text to a new one, once.
    fn lost(app: &Arc<App>, setup: &Setup, connection: Arc<Connection>, why: String) -> Self {
        let mut session = Self::new(app, setup, connection, None, None);
        session.finish(End::SessionGone, why.clone());
        session.end(Gone {
            reason: EndReason::CliError,
            message: why,
        });
        session
    }

    fn new(
        app: &Arc<App>,
        setup: &Setup,
        connection: Arc<Connection>,
        thread: Option<Thread>,
        model: Option<String>,
    ) -> Self {
        let thread_id = thread.as_ref().map(Thread::thread_id).unwrap_or_default();
        Self {
            app: app.clone(),
            cli: setup.cli.clone(),
            thread_id: thread_id.to_owned(),
            folder: path_text(&setup.cwd),
            thread,
            model,
            phase: Phase::Idle,
            sent: 0,
            stop_wanted: false,
            stopping: false,
            deaf: false,
            asks: HashMap::new(),
            said: String::new(),
            images: Images::default(),
            left: HashMap::new(),
            look_at: Instant::now(),
            looking: false,
            can_look: true,
            is_chat: matches!(setup.purpose, Purpose::Chat { .. }),
            ready: VecDeque::new(),
            gone: None,
            work: JoinSet::new(),
            user: connection.users.clone(),
            connection,
            agent_tools: None,
            our_calls: Vec::new(),
        }
    }

    /// Takes in one thing: a reply, or a word of the thread. Cancel safe.
    async fn read(&mut self) {
        let looks = self.can_look && !self.looking && !self.left.is_empty();
        let Some(thread) = &mut self.thread else {
            return;
        };
        tokio::select! {
            // A turn's reply before what the turn says.
            biased;
            Some(done) = self.work.join_next() => {
                // Err: only `kill` ends one early.
                if let Ok(done) = done {
                    self.done(done);
                }
            }
            said = thread.next() => match said {
                Ok(event) => self.tell(event, None),
                Err(end) => self.over(end),
            },
            _ = sleep_until(self.look_at), if looks => self.look(),
        }
    }

    fn done(&mut self, done: Done) {
        match done {
            Done::Started { n, reply } if n == self.sent => self.replied(reply),
            Done::Answered(Some(warning)) => self.warn(warning),
            Done::NotSaid { ask, told_no, why } => {
                (self.ready).push_back(DriverEvent::YesNotSaid { ask, told_no, why });
            }
            Done::Interrupted(Err(e)) => {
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
            | Done::Interrupted(Ok(()))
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

    /// The turn runs. Said by the reply and by the turn itself, whichever is first.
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

    /// Asks Codex to end the running turn, as soon as that can be named.
    fn stop(&mut self) {
        let turn = match &self.phase {
            Phase::Running { turn_id } if !turn_id.is_empty() => turn_id.clone(),
            Phase::Starting | Phase::Running { .. } => {
                self.stop_wanted = true;
                return;
            }
            Phase::Idle | Phase::Lost => return, // its end is in `ready`
        };
        self.stop_wanted = false;
        let (thread, connection) = (self.thread_id.clone(), self.connection.clone());
        self.work
            .spawn(async move { Done::Interrupted(connection.interrupt(&thread, &turn).await) });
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
        self.gone.get_or_insert(gone);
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

    /// Tells the daemon what Codex did; `child`: the subagent that did it.
    fn tell(&mut self, event: Event, child: Option<&str>) {
        let event = match event {
            Event::Child { child_id, event } => return self.tell(*event, Some(&child_id)),
            Event::Ask(ask) => return self.ask(ask, child),
            Event::AskGone(number) => {
                let open = self.asks.iter().find(|(_, open)| open.number == number);
                let Some((&id, _)) = open else {
                    return; // it was answered
                };
                self.asks.remove(&id);
                DriverEvent::AskGone(id)
            }
            Event::LeftRunning {
                id,
                command,
                output,
            } => return self.left_running(id, command, &output, child),
            Event::LeftOutput { id, text } => return self.left_wrote(&id, &text),
            Event::LeftEnded {
                id,
                outcome,
                exit_code,
                output,
            } => return self.left_ended(&id, outcome, exit_code, &output),
            event if child.is_some() => return self.tell_of(child.unwrap_or_default(), event),
            Event::TurnStart { turn_id } => return self.started(turn_id),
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
            Event::ToolStart(tool) => return self.tool_start(tool),
            Event::ToolOutput { id, text } => DriverEvent::ToolOutput { id, text },
            Event::ToolEnd(tool) => {
                self.our_calls.retain(|c| c.id != tool.id);
                // Of a question that waits for the next message it is empty, and stays so.
                let (output, is_error) = tool.result();
                DriverEvent::ToolEnd(ToolEnd {
                    stopped: tool.stopped(),
                    id: tool.id,
                    output,
                    is_error,
                    files: tool.files,
                })
            }
            Event::StillRunning { ids } => DriverEvent::Warning(format!(
                "{} commands of the stopped turn may still run",
                ids.len()
            )),
            Event::Context {
                used,
                max: Some(max),
            } => DriverEvent::Context(Some(ContextNow {
                used,
                max,
                raw: json!({ "totalTokens": used, "maxTokens": max }),
            })),
            Event::Model(model) => DriverEvent::Model(model),
            Event::OtherRights(differs) => return self.other_rights(&differs),
            Event::Warning(text) => DriverEvent::Warning(text),
            Event::Retrying(failure) => {
                DriverEvent::Warning(format!("Codex tries again: {}", failure.message))
            }
            Event::ResumeAt(turn) => DriverEvent::ResumeAt(turn),
            Event::TurnEnd { end, tokens, .. } => {
                return self.turn_end(end, tokens.map(usage).unwrap_or_default());
            }
            Event::Plan(steps) => DriverEvent::Plan(steps.into_iter().map(step).collect()),
            // Codex has no modes and commands to tell, and a compaction shows in the next
            // `Context`.
            Event::Context { max: None, .. }
            | Event::Compacted
            | Event::Mode(_)
            | Event::Commands(_) => return,
        };
        self.ready.push_back(event);
    }

    /// The command of the call `id` runs on without its turn: from now on it is a background shell.
    fn left_running(&mut self, id: String, command: String, output: &str, child: Option<&str>) {
        if !self.is_chat || self.left.contains_key(&id) {
            return;
        }
        let thread = child.unwrap_or(&self.thread_id);
        let folder = images::folder(&self.app.data_dir);
        let (mut left, path) = match Left::new(thread, &folder) {
            Ok((left, path)) => (left, Some(path)),
            Err(e) => {
                let left = Left::without_file(thread);
                self.warn(format!("what a command writes is not kept: {e}"));
                (left, None)
            }
        };
        let written = left.wrote(output);
        if self.left.is_empty() {
            self.look_at = Instant::now() + LOOK_EVERY;
        }
        self.left.insert(id.clone(), left);
        self.background(BackgroundLine::Started {
            task: id.clone(),
            shell: Some((id.clone(), command)),
        });
        if let Some(path) = path {
            self.background(BackgroundLine::Output {
                task: id,
                path,
                ours: true,
            });
        }
        self.kept(written);
    }

    fn left_wrote(&mut self, id: &str, text: &str) {
        if let Some(left) = self.left.get_mut(id) {
            let written = left.wrote(text);
            self.kept(written);
        }
    }

    fn kept(&mut self, written: std::io::Result<()>) {
        if let Err(e) = written {
            self.warn(format!("what a command writes is not kept any more: {e}"));
        }
    }

    /// Codex says how it ended. One that it ended itself has the exit code -1 (after `terminate`) or
    /// that of a signal (after `clean`): after a Stop of the user's that is `stopped`. A code of its
    /// own means that it was over before the Stop reached it.
    fn left_ended(&mut self, id: &str, outcome: ToolOutcome, code: Option<i64>, output: &str) {
        let Some(left) = self.left.get_mut(id) else {
            return;
        };
        // A process has no exit code below 0.
        let code = code.filter(|c| *c >= 0);
        let its_own = code.is_some_and(|c| c < 128);
        let stopped = left.stop != Ending::No && !its_own
            || matches!(outcome, ToolOutcome::Stopped | ToolOutcome::Declined);
        let written = left.wrote_in_all(output);
        self.kept(written);
        let (status, code) = match (outcome, code) {
            _ if stopped => (ShellStatus::Stopped, None),
            (ToolOutcome::Done, None) | (_, Some(0)) => (ShellStatus::Done, code),
            _ => (ShellStatus::Failed, code),
        };
        self.over_with(id, status, code.and_then(|c| i32::try_from(c).ok()));
    }

    fn over_with(&mut self, id: &str, status: ShellStatus, exit_code: Option<i32>) {
        if self.left.remove(id).is_some() {
            self.background(BackgroundLine::Ended {
                task: id.to_owned(),
                status,
                exit_code,
                output: None,
            });
        }
    }

    fn background(&mut self, line: BackgroundLine) {
        self.ready.push_back(DriverEvent::Background(line));
    }

    fn end_asked(&mut self, id: String, reply: Result<(), Error>) {
        let Some(left) = self.left.get_mut(&id) else {
            return; // it is over
        };
        match reply {
            Ok(()) if self.can_look => {
                left.stop = Ending::Asked;
                self.look_at = Instant::now() + LOOK_AFTER_STOP;
            }
            // There is nothing to look at: Codex's word must do.
            Ok(()) => self.over_with(&id, ShellStatus::Stopped, None),
            Err(Error::Closed(_)) => {} // it ends with its process, which the thread says next
            Err(e) => {
                let why = match e.not_served() {
                    true => "this version of Codex cannot end a single command; it still runs. \
                             Update Codex, or end it in a terminal"
                        .into(),
                    false => format!("{e}; it may still run"),
                };
                self.not_ended(id, why);
            }
        }
    }

    fn not_ended(&mut self, id: String, why: String) {
        if let Some(left) = self.left.get_mut(&id) {
            left.stop = Ending::No;
            self.background(BackgroundLine::NotEnded { task: id, why });
        }
    }

    /// Asks Codex what still runs, in each thread that left something.
    fn look(&mut self) {
        self.looking = true;
        self.look_at = Instant::now() + LOOK_EVERY;
        let threads: BTreeSet<_> = self.left.values().map(|l| l.thread.clone()).collect();
        for thread in threads {
            let asked = (self.left.iter())
                .filter(|(_, l)| l.thread == thread && l.stop == Ending::Asked)
                .map(|(id, _)| id.clone())
                .collect();
            let connection = self.connection.clone();
            self.work.spawn(async move {
                let runs = connection.left_running(&thread).await;
                Done::Looked {
                    thread,
                    asked,
                    runs,
                }
            });
        }
    }

    /// Codex lists what runs. A command that it lists no more is over, though it may be about to say
    /// how: so that counts the second time, or at once after a Stop.
    fn looked(
        &mut self,
        thread: &str,
        asked: &[String],
        runs: Result<HashMap<String, String>, Error>,
    ) {
        self.looking = false;
        let runs: HashSet<String> = match runs {
            Ok(runs) => runs.into_keys().collect(),
            Err(Error::Closed(_)) => return, // the thread says next that all is over
            Err(e) => {
                self.can_look &= !e.not_served();
                self.warn(format!("Codex did not say which commands still run: {e}"));
                // A Stop must get its answer.
                for id in asked {
                    let why = "Codex did not say whether it has ended; it may still run";
                    self.not_ended(id.clone(), why.into());
                }
                return;
            }
        };
        let here: Vec<_> = (self.left.iter())
            .filter(|(_, l)| l.thread == thread)
            .map(|(id, _)| id.clone())
            .collect();
        for id in here {
            let was_asked = asked.contains(&id);
            let Some(left) = self.left.get_mut(&id) else {
                continue;
            };
            let missing = !runs.contains(&id);
            match (missing, was_asked) {
                (true, true) => self.over_with(&id, ShellStatus::Stopped, None),
                (true, false) if left.missing => self.over_with(&id, ShellStatus::Unknown, None),
                (false, true) => {
                    self.not_ended(id, "Codex was asked to end it, and it still runs".into());
                }
                _ => left.missing = missing,
            }
        }
    }

    /// What the subagent `agent` does goes into its own chat.
    fn tell_of(&mut self, agent: &str, event: Event) {
        let call = agent.to_owned();
        let said = match event {
            Event::ToolStart(tool) => {
                let started = (tool.kind == ToolKind::Agent).then(|| agent_started(&tool.id));
                let line = AgentLine::ToolUse(Box::new(SubagentToolUseLine {
                    parent_tool_use_id: call.clone(),
                    tool_use_id: tool.id,
                    name: tool.name,
                    kind: tool.kind,
                    input: tool.input,
                    model: None,
                    agent_id: Some(call),
                    subagent_type: None,
                    task_description: None,
                }));
                self.ready.push_back(DriverEvent::Agent(line));
                self.ready.extend(started);
                return;
            }
            Event::ToolEnd(tool) => {
                let (content, is_error) = tool.result();
                let line = AgentLine::ToolResult(SubagentToolResultLine {
                    parent_tool_use_id: call,
                    stopped: tool.stopped(),
                    tool_use_id: tool.id,
                    content,
                    is_error,
                    files: tool.files,
                });
                self.ready.push_back(DriverEvent::Agent(line));
                return;
            }
            Event::TextStart => Said::TextStart,
            Event::Text(text) => Said::Text(text),
            Event::Thinking(text) => Said::Thinking(text),
            Event::BlockEnd => Said::BlockEnd,
            Event::ToolOutput { id, text } => Said::ToolOutput { id, text },
            // Its turns are its parent's doing, and its context is its own.
            _ => return,
        };
        let line = AgentLine::Said { call, said };
        self.ready.push_back(DriverEvent::Agent(line));
    }

    /// Codex may do something else from now on than the user picked. The chat never shows that as a
    /// mode of its own: its turn ends here, and the next message opens another thread.
    fn other_rights(&mut self, differs: &[String]) {
        let message = format!("Codex changed this chat's rights: {}", differs.join("; "));
        if matches!(self.phase, Phase::Starting | Phase::Running { .. }) {
            self.fail(EndReason::CliError, message.clone());
        }
        // Without its thread the turn is stopped, also one that has not started yet, and its asks
        // are refused.
        self.end(Gone {
            reason: EndReason::CliError,
            message,
        });
        self.phase = Phase::Lost;
    }

    fn ask(&mut self, mut ask: translate::Ask, child: Option<&str>) {
        let id = AskId::next();
        let questions = match &ask.what {
            AskKind::Question(questions) => Some(questions.clone()),
            _ => None,
        };
        let asked = Asked {
            number: ask.id,
            questions,
            by_agent: child.is_some(),
        };
        self.asks.insert(id, asked);
        if !matches!(self.phase, Phase::Starting | Phase::Running { .. }) {
            // Of a subagent that has not heard yet that its parent's turn is over, or of a turn
            // nobody sent for: there is no reply that could show it.
            return self.reply(id, Answer::Deny, None);
        }
        if self.stopping {
            return; // refused at the turn's end
        }
        // A subagent of Codex has no use of our tools: only the reply starts agents.
        let own = child.is_none() && self.agent_tools.is_some();
        let ours = match &ask.what {
            AskKind::Server { server, .. } => own && server == agent_tools::SERVER,
            AskKind::Question(questions) if own => {
                let call = asks::questioned(questions, &self.our_calls);
                ask.tool_id = call.map(|c| c.id.clone()).or(ask.tool_id);
                false
            }
            _ => false,
        };
        let agent = child.map(str::to_owned);
        let mut ask = asks::present(id, ask, agent, &self.folder);
        if ours {
            ask = asks::about_ours(ask, &mut self.our_calls);
        }
        self.ready.push_back(DriverEvent::Ask(ask));
    }

    fn tool_start(&mut self, tool: translate::ToolStart) {
        // Ours: an agent that starts with it is the daemon's, not one of Codex. A thread without them
        // can have a server of the user's with that name.
        let ours = (self.agent_tools.as_ref()).and_then(|_| {
            tool.name
                .strip_prefix(agent_tools::SERVER)?
                .strip_prefix('.')
        });
        if let Some(ours) = ours
            && let Some((name, kind, input)) = agent_tools::row(ours, &tool.input)
        {
            self.our_calls.push(OurCall {
                id: tool.id.clone(),
                tool: ours.to_owned(),
                input: tool.input,
                asked: false,
            });
            return self.ready.push_back(DriverEvent::ToolStart(ToolStart {
                id: tool.id,
                name: name.into(),
                kind,
                input,
            }));
        }
        let agent = (tool.kind == ToolKind::Agent).then(|| agent_started(&tool.id));
        self.ready.push_back(DriverEvent::ToolStart(ToolStart {
            id: tool.id,
            name: tool.name,
            kind: tool.kind,
            input: tool.input,
        }));
        self.ready.extend(agent);
    }

    fn turn_end(&mut self, end: translate::TurnEnd, usage: Value) {
        if !matches!(self.phase, Phase::Starting | Phase::Running { .. }) {
            return; // of a turn nobody sent for, or one that was given up
        }
        self.phase = Phase::Idle;
        self.images = Images::default();
        self.our_calls.clear();
        // Codex takes back its own. These are of its subagents, which are over with it.
        for ask in self.asks.keys().copied().collect::<Vec<_>>() {
            self.reply(ask, Answer::Deny, None);
        }
        let mut text = std::mem::take(&mut self.said);
        let end = match end {
            translate::TurnEnd::Completed => End::Completed,
            translate::TurnEnd::Interrupted => End::Interrupted,
            translate::TurnEnd::Failed(failure) => {
                text = failure_text(&self.app, &self.cli, &failure);
                End::Failed {
                    reason: failure.kind.end_reason(),
                    api_status: None,
                    message: text.clone(),
                }
            }
        };
        self.ready.push_back(DriverEvent::TurnEnd(TurnEnd {
            end,
            text,
            session_id: Some(self.thread_id.clone()),
            usage,
            denied: 0,
            cost_turn: None,
            cost_session: None,
            context_follows: false,
        }));
    }

    /// Tells Codex the answer to an ask. Nothing is sent for one that was answered or that Codex
    /// took back.
    ///
    /// Codex waits until it hears something. So if it cannot take a yes, or may not get it, it is
    /// told no: a yes is said once and never tried again.
    ///
    /// `words` follow the answer as a message in the running turn, if it still runs.
    fn reply(&mut self, ask: AskId, answer: Answer, words: Option<String>) {
        let (Some(asked), Some(thread)) = (self.asks.remove(&ask), &self.thread) else {
            return;
        };
        let words = words.map(|text| {
            let turn = match &self.phase {
                Phase::Running { turn_id } => turn_id.clone(),
                // Codex refuses a message for a turn without a name.
                Phase::Idle | Phase::Starting | Phase::Lost => String::new(),
            };
            let (connection, thread) = (self.connection.clone(), self.thread_id.clone());
            async move {
                let steered = connection
                    .steer(&thread, &turn, &[Input::Text { text }])
                    .await;
                (steered.err()).map(|e| format!("Codex did not hear why the user said no: {e}"))
            }
        });
        let say = |answer| thread.answer(&self.connection, asked.number, answer);
        let no = (answer != Answer::Deny).then(|| say(Answer::Deny));
        let said = say(answer);
        self.work.spawn(async move {
            let could_not = |e| format!("Codex could not take a no: {e}");
            let Some(no) = no else {
                return Done::Answered(match (said.await, words) {
                    (Ok(()), Some(words)) => words.await,
                    (Ok(()) | Err(Error::AskGone | Error::Closed(_)), _) => None,
                    (Err(e), _) => Some(could_not(e)),
                });
            };
            let (told_no, why) = match said.await {
                Ok(()) => return Done::Answered(None),
                Err(Error::AskGone | Error::Closed(_)) => (false, GONE.to_owned()),
                // The ask is still open.
                Err(e) => match no.await {
                    Ok(()) => (
                        true,
                        format!("Codex could not take the yes; it was told no: {e}"),
                    ),
                    Err(Error::AskGone | Error::Closed(_)) => (false, GONE.to_owned()),
                    Err(e) => (false, could_not(e)),
                },
            };
            Done::NotSaid { ask, told_no, why }
        });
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
        (self.stop_wanted, self.stopping, self.deaf) = (false, false, false);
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
            (Say::Deny(no), Some(open)) => (Answer::Deny, asks::words(no, open.by_agent)),
        };
        self.reply(ask, answer, words);
    }

    fn refuse(&mut self, ask: AskId, _why: &str) {
        if !self.stopping {
            // Codex has no field for a reason, and an aside gets no message but its question.
            self.reply(ask, Answer::Deny, None);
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
    /// either, and the turn could go on unseen: then the process has to end.
    fn kill(&mut self) {
        self.ready.clear();
        if self.deaf && self.gone.is_none() {
            self.phase = Phase::Lost;
            self.connection.kill(); // `next` says when it is dead
            return;
        }
        self.end(Gone {
            reason: EndReason::Crashed,
            message: "this Codex conversation was ended".into(),
        });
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

/// The settings of a thread that has the agent tools (ADR 0031), beside the user's own servers. Codex
/// ends a call after `tool_timeout_sec`, so that is more than the longest wait.
fn tools_config(given: &Given) -> Map<String, Value> {
    let mut server = given.server();
    server["tool_timeout_sec"] = (agent_tools::MAX_WAIT_SECS + 20).into();
    let servers = json!({ agent_tools::SERVER: server });
    Map::from_iter([("mcp_servers".to_owned(), servers)])
}

/// Dropped as it is, too: the user's commands must not lose their process before they are ended.
impl Drop for CodexSession {
    fn drop(&mut self) {
        self.close_thread();
    }
}

/// A subagent's own id, by which its asks name it, is that of its call.
fn agent_started(id: &str) -> DriverEvent {
    DriverEvent::Agent(AgentLine::Started(TaskStartedLine {
        task_id: Some(id.to_owned()),
        tool_use_id: Some(id.to_owned()),
        description: None,
        subagent_type: None,
        task_type: None,
        background: false,
    }))
}

/// Codex knows three states of a step. One we do not know is not said to be done.
fn step(step: Step) -> PlanStep {
    let status = match step.status {
        Status::InProgress => TaskStatus::InProgress,
        Status::Completed => TaskStatus::Completed,
        Status::Pending
        | Status::Failed
        | Status::Declined
        | Status::Interrupted
        | Status::Unknown => TaskStatus::Pending,
    };
    PlanStep {
        text: step.text,
        status,
    }
}

fn refused_fork(e: &Error) -> bool {
    matches!(e, Error::Refused { method, .. } if *method == "thread/fork")
}

/// Why there is no conversation. Nothing was sent.
fn not_open(app: &App, cli: &Cli, e: &Error) -> Gone {
    let reason = match e {
        Error::Spawn(_) => EndReason::SpawnFailed,
        Error::Closed(_) => EndReason::Crashed,
        _ => EndReason::CliError,
    };
    Gone {
        reason,
        message: app.codex.explain(&cli.bin, e),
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
mod tests {
    use super::super::connection::tests::{Played, SOON, done, play, settings_of, turn};
    use super::super::wire::Granted;
    use super::*;
    use crate::control::permissions::No;
    use crate::data::store::Store;
    use clerse_protocol::{Allow, AttachmentInput, Driver};
    use tokio::time::timeout;

    fn setup(mode: PermissionMode) -> Setup {
        Setup {
            cli: Cli {
                account: 2,
                driver: Driver::Codex,
                bin: "codex".into(),
                config_dir: None,
            },
            cwd: "/p".into(),
            model: None,
            effort: None,
            purpose: Purpose::Chat { mode },
            chat_key: String::new(),
            agent_tools: false,
            own_settings: true,
        }
    }

    /// A chat on thread "t" whose Codex is played by the test.
    struct Chat {
        _dir: tempfile::TempDir,
        codex: Played,
        session: CodexSession,
        setup: Setup,
    }

    async fn chat(limits: Limits) -> Chat {
        chat_with_queue(limits, 8).await
    }

    /// `queue`: how many messages can wait for Codex to read them.
    async fn chat_with_queue(limits: Limits, queue: usize) -> Chat {
        let dir = tempfile::tempdir().unwrap();
        let app = App::for_test(Store::open(&dir.path().join("c.db")).unwrap());
        let mut codex = play(limits, queue);
        let granted = Granted {
            access: Access::Auto,
            cwd: json!("/p"),
        };
        let thread = Thread::new(codex.opens("t").await, granted);
        let setup = setup(PermissionMode::Auto);
        let connection = codex.connection.clone();
        let model = Some("m".into());
        let session = CodexSession::new(&app, &setup, connection, Some(thread), model);
        Chat {
            _dir: dir,
            codex,
            session,
            setup,
        }
    }

    impl Chat {
        fn send(&mut self, text: &str) -> Result<(), NotSent> {
            let prompt = Prompt {
                text: text.into(),
                attachments: vec![],
            };
            self.session.send(&prompt, &self.setup)
        }

        async fn next(&mut self) -> DriverEvent {
            let event = timeout(SOON, self.session.next()).await;
            event.expect("an event").unwrap()
        }

        /// Sends a message that Codex takes as turn `id`.
        async fn runs(&mut self, id: &str) {
            self.send("hi").unwrap();
            let reply = json!({ "result": { "turn": { "id": id } } });
            self.codex.serves("turn/start", reply).await;
            self.codex.tells("turn/started", "t", turn(id, "")).await;
            let session_id = "t".to_owned();
            assert_eq!(self.next().await, DriverEvent::Opened { session_id });
            assert_eq!(self.next().await, DriverEvent::Model("m".into()));
        }

        async fn ask(&mut self) -> crate::drivers::event::Ask {
            match self.next().await {
                DriverEvent::Ask(ask) => ask,
                other => panic!("{other:?}"),
            }
        }

        /// The user's yes to `asked` did not get there: was Codex told no?
        async fn yes_not_said(&mut self, asked: AskId) -> &'static str {
            match self.next().await {
                DriverEvent::YesNotSaid { ask, told_no, why } => {
                    assert_eq!((ask, why.contains("it was told no")), (asked, told_no));
                    if told_no { "told no" } else { "gone" }
                }
                other => panic!("{other:?}"),
            }
        }

        fn deny(&mut self, ask: AskId, no: No) {
            self.session.answer(Verdict::for_test(ask, Say::Deny(no)));
        }

        /// Codex names the rights of `thread` anew.
        async fn now_has(&self, thread: &str, settings: Value) {
            let params = json!({ "threadSettings": settings });
            let method = "thread/settings/updated";
            self.codex.tells(method, thread, params).await;
        }

        /// The chat is over, and nobody can send in it.
        async fn is_given_up(&mut self) {
            let gone = timeout(SOON, self.session.next()).await.expect("an end");
            let gone = gone.unwrap_err();
            assert!(gone.message.contains("rights"), "{gone:?}");
            assert!(self.send("more").is_err());
        }

        /// Codex asks two questions with the same text.
        async fn asks_two(&mut self, id: i64) -> crate::drivers::event::Ask {
            let options = json!([{ "label": "A", "description": "" }]);
            let q =
                |id| json!({ "id": id, "question": "Which?", "header": "H", "options": options });
            let params = json!({ "threadId": "t", "turnId": "x", "itemId": "i",
                "isBlocking": true, "questions": [q("a"), q("b")] });
            let method = "item/tool/requestUserInput";
            let ask = json!({ "id": id, "method": method, "params": params });
            self.codex.says(ask).await;
            self.ask().await
        }

        fn allow(&mut self, ask: AskId) {
            let say = Say::Allow { input: None };
            self.session.answer(Verdict::for_test(ask, say));
        }

        async fn ends(&mut self) -> TurnEnd {
            match self.next().await {
                DriverEvent::TurnEnd(end) => end,
                other => panic!("{other:?}"),
            }
        }
    }

    const LIST: &str = "thread/backgroundTerminals/list";
    const TERMINATE: &str = "thread/backgroundTerminals/terminate";

    impl Chat {
        /// A turn that leaves the command `c` running; returns the file with what it writes.
        async fn leaves_one(&mut self) -> std::path::PathBuf {
            self.runs("x").await;
            let item = json!({ "type": "commandExecution", "id": "c", "command": "make",
                "processId": "7" });
            let started = json!({ "item": item });
            self.codex.tells("item/started", "t", started).await;
            self.wrote("one\n").await;
            let end = turn("x", "completed");
            self.codex.tells("turn/completed", "t", end).await;
            let mut file = None;
            loop {
                match self.next().await {
                    DriverEvent::Background(BackgroundLine::Started { task, shell }) => {
                        assert_eq!(
                            (task.as_str(), shell),
                            ("c", Some(("c".into(), "make".into())))
                        );
                    }
                    DriverEvent::Background(BackgroundLine::Output { path, ours, .. }) => {
                        assert!(ours);
                        file = Some(path);
                    }
                    DriverEvent::TurnEnd(_) => return file.expect("before the turn's end"),
                    _ => {}
                }
            }
        }

        async fn wrote(&self, text: &str) {
            let delta = json!({ "itemId": "c", "turnId": "x", "delta": text });
            let method = "item/commandExecution/outputDelta";
            self.codex.tells(method, "t", delta).await;
        }

        async fn over(&self, code: i64) {
            let item = json!({ "type": "commandExecution", "id": "c", "status": "failed",
                "exitCode": code });
            let ended = json!({ "item": item });
            self.codex.tells("item/completed", "t", ended).await;
        }

        /// The next line about the background; Codex answers with `replies` meanwhile.
        async fn hears(&mut self, replies: Vec<(&str, Value)>) -> BackgroundLine {
            let codex = &mut self.codex;
            let session = &mut self.session;
            let answers = async {
                for (method, reply) in replies {
                    codex.serves(method, reply).await;
                }
                std::future::pending::<()>().await;
            };
            let line = async {
                loop {
                    if let DriverEvent::Background(line) = session.next().await.unwrap() {
                        return line;
                    }
                }
            };
            tokio::select! {
                line = timeout(LOOK_EVERY * 8, line) => line.expect("a line"),
                () = answers => unreachable!(),
            }
        }
    }

    fn ended(status: ShellStatus, exit_code: Option<i32>) -> BackgroundLine {
        BackgroundLine::Ended {
            task: "c".into(),
            status,
            exit_code,
            output: None,
        }
    }

    fn listed(ids: &[&str]) -> (&'static str, Value) {
        let entries = ids
            .iter()
            .map(|id| json!({ "itemId": id, "processId": "7" }));
        let data: Vec<_> = entries.collect();
        (
            LIST,
            json!({ "result": { "data": data, "nextCursor": null } }),
        )
    }

    #[tokio::test]
    async fn a_command_left_running_is_a_shell_through_the_next_turn() {
        let mut chat = chat(Limits::default()).await;
        let file = chat.leaves_one().await;
        chat.wrote("two\n").await;
        // Unread when the next message goes out: that must not lose its end.
        chat.over(3).await;
        chat.send("more").unwrap();
        let line = chat.next().await;
        let failed = ended(ShellStatus::Failed, Some(3));
        assert_eq!(line, DriverEvent::Background(failed));
        assert_eq!(std::fs::read_to_string(file).unwrap(), "one\ntwo\n");
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_ends_one_command_or_says_that_it_did_not() {
        let asked = || (TERMINATE, json!({ "result": { "terminated": true } }));
        let refusal = json!({ "error": { "code": -32601, "message": "?" } });
        for (replies, says) in [
            (vec![asked(), listed(&[])], None),
            (vec![asked(), listed(&["c"])], Some("it still runs")),
            (
                vec![(TERMINATE, refusal.clone())],
                Some("cannot end a single command"),
            ),
            (vec![asked(), (LIST, refusal)], Some("may still run")),
        ] {
            let mut chat = chat(Limits::default()).await;
            chat.leaves_one().await;
            chat.session.stop_task("c");
            match (chat.hears(replies).await, says) {
                (line, None) => assert_eq!(line, ended(ShellStatus::Stopped, None)),
                (BackgroundLine::NotEnded { why, .. }, Some(says)) => {
                    assert!(why.contains(says), "{why}");
                    // It can be tried again.
                    chat.session.stop_task("c");
                    let sent = chat.hears(vec![asked(), listed(&[])]);
                    assert_eq!(sent.await, ended(ShellStatus::Stopped, None));
                }
                other => panic!("{other:?}"),
            }
        }
        // Codex says its end by itself (recorded: exit code 143).
        let mut chat = chat(Limits::default()).await;
        chat.leaves_one().await;
        chat.session.stop_task("c");
        chat.over(143).await;
        let line = chat.hears(vec![asked()]).await;
        assert_eq!(line, ended(ShellStatus::Stopped, None));
    }

    /// Codex lives on with its other chats: what one of them left running is over with it, or is still
    /// there to be stopped.
    #[tokio::test(start_paused = true)]
    async fn a_chat_nobody_goes_on_with_ends_what_it_left_running() {
        let asked = (TERMINATE, json!({ "result": { "terminated": true } }));
        let refused = (
            TERMINATE,
            json!({ "error": { "code": -32600, "message": "no" } }),
        );
        for (replies, ends) in [(vec![asked, listed(&[])], true), (vec![refused], false)] {
            let mut chat = chat(Limits::default()).await;
            assert!(!chat.session.leaves());
            chat.leaves_one().await;
            assert!(chat.session.leaves());
            let (codex, session) = (&mut chat.codex, &mut chat.session);
            let (lines, ()) = tokio::join!(session.end_left(), async {
                for (method, reply) in replies {
                    codex.serves(method, reply).await;
                }
            });
            match &lines[..] {
                [line] if ends => assert_eq!(*line, ended(ShellStatus::Stopped, None)),
                [BackgroundLine::NotEnded { why, .. }] if !ends => {
                    assert!(why.contains("may still run"), "{why}");
                }
                other => panic!("{other:?}"),
            }
            assert_eq!(session.leaves(), !ends);
        }
        // Codex does not answer: nobody waits for ever, and nothing is said to be over.
        let mut chat = chat(Limits::default()).await;
        chat.leaves_one().await;
        assert_eq!(chat.session.end_left().await, []);
        assert!(chat.session.leaves());
    }

    /// The Stop of a turn ends its commands. One that could not be ended was in no list so far.
    #[tokio::test]
    async fn a_command_that_a_stop_could_not_end_is_left_running() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        let item = json!({ "type": "commandExecution", "id": "c", "command": "make",
            "processId": "7" });
        let started = json!({ "item": item });
        chat.codex.tells("item/started", "t", started).await;
        chat.session.interrupt();
        chat.codex.serves("turn/interrupt", done()).await;
        let end = turn("x", "interrupted");
        chat.codex.tells("turn/completed", "t", end).await;
        while !matches!(chat.next().await, DriverEvent::TurnEnd(_)) {}
        let (codex, session) = (&mut chat.codex, &mut chat.session);
        let (lines, ()) = tokio::join!(session.end_left(), async {
            for _ in 0..2 {
                let no = json!({ "error": { "code": -32600, "message": "no" } });
                codex.serves(TERMINATE, no).await;
            }
        });
        let is = (lines.first(), lines.last());
        assert!(
            matches!(
                is,
                (
                    Some(BackgroundLine::Started { .. }),
                    Some(BackgroundLine::NotEnded { .. })
                )
            ),
            "{lines:?}"
        );
        assert!(session.leaves());
    }

    /// `background-terminals`: a turn leaves three commands running. One ends by itself with exit 3,
    /// one is ended by a Stop, one goes on.
    #[tokio::test]
    async fn the_recorded_commands_end_as_they_did() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../dev/fixtures/codex/background-terminals.jsonl");
        let text = std::fs::read_to_string(file).unwrap();
        let mut lines = text
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap());
        let start = lines.next().unwrap()["msg"].take();
        assert_eq!(start["method"], "turn/start");
        let recorded = start["params"]["threadId"].as_str().unwrap().to_owned();
        let mut chat = chat(Limits::default()).await;
        chat.send("hi").unwrap();

        let mut files = HashMap::new();
        let mut names: HashMap<String, String> = HashMap::new();
        let mut ends = HashMap::new();
        // Until the thread is given up.
        for mut line in lines.take_while(|l| l["msg"]["method"] != "thread/unsubscribe") {
            let mut msg = line["msg"].take();
            if line["dir"] == "send" {
                if msg["method"] == TERMINATE {
                    let id = names["stop"].clone();
                    chat.session.stop_task(&id);
                }
                continue;
            }
            if msg["params"]["threadId"] == *recorded {
                msg["params"]["threadId"] = json!("t");
            }
            if msg["result"]["turn"].is_object() {
                chat.codex.serves("turn/start", msg).await;
            } else if msg["result"]["terminated"].is_boolean() {
                let next = chat.session.next();
                let sent = tokio::select! {
                    event = next => panic!("{event:?}"),
                    sent = chat.codex.serves(TERMINATE, msg) => sent,
                };
                assert_eq!(sent["threadId"], "t");
            } else if msg["method"].is_string() && msg["method"] != "thread/started" {
                chat.codex.says(msg).await;
            }
            while let Ok(event) = timeout(Duration::from_millis(1), chat.session.next()).await {
                match event.unwrap() {
                    DriverEvent::Background(BackgroundLine::Started { task, shell }) => {
                        let name = shell.unwrap().1[2..6].to_owned();
                        names.insert(name, task);
                    }
                    DriverEvent::Background(BackgroundLine::Output { task, path, .. }) => {
                        files.insert(task, path);
                    }
                    DriverEvent::Background(BackgroundLine::Ended {
                        task,
                        status,
                        exit_code,
                        ..
                    }) => {
                        ends.insert(task, (status, exit_code));
                    }
                    DriverEvent::Background(line) => panic!("{line:?}"),
                    _ => {}
                }
            }
        }
        let end = |name: &str| ends.get(&names[name]).copied();
        assert_eq!(end("ends"), Some((ShellStatus::Failed, Some(3))));
        assert_eq!(end("stop"), Some((ShellStatus::Stopped, None)));
        assert_eq!(end("left"), None, "it still runs");
        let wrote = |name: &str| std::fs::read_to_string(&files[&names[name]]).unwrap();
        let lines = |name: &str, from: i32, to: i32| -> String {
            (from..=to).map(|i| format!("{name} {i}\n")).collect()
        };
        // Codex sends no piece with the first line: it comes with the end.
        assert_eq!(wrote("ends"), lines("ends", 1, 20));
        assert_eq!(wrote("stop"), lines("stop", 1, 22));
        assert!(wrote("left").starts_with("left 2\n"));
    }

    /// It was over before Codex got the Stop.
    #[tokio::test]
    async fn an_exit_code_of_its_own_stands_after_a_stop() {
        for (code, end) in [
            (3, ended(ShellStatus::Failed, Some(3))),
            (0, ended(ShellStatus::Done, Some(0))),
            (-1, ended(ShellStatus::Stopped, None)),
        ] {
            let mut chat = chat(Limits::default()).await;
            chat.leaves_one().await;
            chat.session.stop_task("c");
            chat.over(code).await;
            let asked = (TERMINATE, json!({ "result": { "terminated": false } }));
            assert_eq!(chat.hears(vec![asked]).await, end, "{code}");
        }
        // Nobody here asked for it.
        let mut chat = chat(Limits::default()).await;
        chat.leaves_one().await;
        chat.over(-1).await;
        assert_eq!(chat.hears(vec![]).await, ended(ShellStatus::Failed, None));
    }

    #[tokio::test(start_paused = true)]
    async fn a_command_that_codex_lists_no_more_is_over() {
        let mut chat = chat(Limits::default()).await;
        chat.leaves_one().await;
        let looks = vec![
            listed(&["c"]),
            listed(&[]),
            listed(&["c"]),
            listed(&[]),
            listed(&[]),
        ];
        let line = chat.hears(looks).await;
        assert_eq!(line, ended(ShellStatus::Unknown, None));
        chat.codex.is_quiet().await;
    }

    #[tokio::test]
    async fn what_a_side_question_leaves_running_is_no_shell_and_ends_with_it() {
        let mut chat = chat(Limits::default()).await;
        chat.session.is_chat = false;
        chat.runs("x").await;
        let item = json!({ "type": "commandExecution", "id": "c", "processId": "7" });
        let started = json!({ "item": item });
        chat.codex.tells("item/started", "t", started).await;
        let end = turn("x", "completed");
        chat.codex.tells("turn/completed", "t", end).await;
        loop {
            match chat.next().await {
                DriverEvent::Background(line) => panic!("{line:?}"),
                DriverEvent::TurnEnd(_) => break,
                _ => {}
            }
        }
        drop(chat.session);
        let ended = json!({ "result": { "terminated": true } });
        let sent = chat.codex.serves(TERMINATE, ended).await;
        assert_eq!(sent["processId"], "7");
    }

    fn decision(id: i64, says: &str) -> Value {
        json!({ "id": id, "result": { "decision": says } })
    }

    fn failed_because(end: &TurnEnd) -> &str {
        match &end.end {
            End::Failed { message, .. } => message,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn only_the_mode_of_a_chat_gives_more_than_reading() {
        let chat = |mode| access(&Purpose::Chat { mode });
        assert_eq!(chat(PermissionMode::Auto), Access::Auto);
        assert_eq!(chat(PermissionMode::Bypass), Access::Bypass);
        assert_eq!(access(&Purpose::Aside), Access::Aside);
        assert_eq!(access(&Purpose::Describe), Access::Aside);
    }

    #[test]
    fn a_thread_takes_only_turns_of_its_login_folder_and_mode() {
        let auto = setup(PermissionMode::Auto);
        let but = |change: fn(&mut Setup)| {
            let mut wanted = auto.clone();
            change(&mut wanted);
            CodexSession::fits(&auto, &wanted)
        };
        assert!(but(|_| {}));
        assert!(
            but(|s| s.model = Some("n".into())),
            "it goes with the message"
        );
        assert!(but(|s| s.effort = Some("low".into())));
        assert!(!but(|s| s.purpose = setup(PermissionMode::Bypass).purpose));
        assert!(!but(|s| s.purpose = Purpose::Aside));
        assert!(!but(|s| s.cwd = "/q".into()));
        assert!(!but(|s| s.cli.config_dir = Some("/other".into())));
        assert!(!but(|s| s.cli.account = 3));
        assert!(!but(|s| s.agent_tools = true));
        let mut named = auto.clone();
        named.model = Some("n".into());
        assert!(!CodexSession::fits(&named, &auto), "Codex would keep it");
    }

    #[tokio::test]
    async fn an_unconfirmed_message_is_not_sent_twice() {
        let limits = Limits {
            request: Duration::from_millis(100),
            ..Limits::default()
        };
        let mut chat = chat(limits).await;
        chat.send("delete it").unwrap();
        assert_eq!(chat.codex.sent().await["method"], "turn/start");
        let end = chat.ends().await;
        assert!(failed_because(&end).contains("it may still run it"));
        assert_eq!(end.session_id, None);
        assert!(chat.send("again").is_err(), "nothing goes there any more");
        chat.codex.is_quiet().await;
        // Given up, it is stopped when it starts after all.
        drop(chat.session);
        chat.codex.tells("turn/started", "t", turn("x", "")).await;
        let stopped = chat.codex.serves("turn/interrupt", done()).await;
        assert_eq!(stopped, json!({ "threadId": "t", "turnId": "x" }));
    }

    #[tokio::test]
    async fn a_refused_message_fails_its_turn_and_the_next_one_goes_out() {
        let mut chat = chat(Limits::default()).await;
        chat.send("hi").unwrap();
        let no = json!({ "error": { "code": -32600, "message": "not now" } });
        chat.codex.serves("turn/start", no).await;
        let end = chat.ends().await;
        assert!(failed_because(&end).contains("not now"), "{end:?}");
        chat.runs("x").await;
    }

    #[tokio::test]
    async fn an_ask_is_answered_once_and_only_while_it_is_open() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        chat.codex.asks(5, "t").await;
        let ask = chat.ask().await;
        assert_eq!(
            (ask.allow, &ask.input["command"]),
            (Allow::Always, &json!("ls"))
        );
        chat.allow(ask.id);
        chat.allow(ask.id); // the bridge gives no second one
        chat.session.refuse(ask.id, "no");
        let end = turn("x", "completed");
        assert_eq!(chat.codex.sent().await, decision(5, "accept"));
        assert_eq!(chat.yes_not_said(ask.id).await, "gone");
        // Codex confirms it: the card is gone already.
        let resolved = json!({ "requestId": 5 });
        chat.codex
            .tells("serverRequest/resolved", "t", resolved)
            .await;
        // One that Codex takes back.
        chat.codex.asks(6, "t").await;
        let resolved = json!({ "requestId": 6 });
        chat.codex
            .tells("serverRequest/resolved", "t", resolved)
            .await;
        let ask = chat.ask().await;
        assert_eq!(chat.next().await, DriverEvent::AskGone(ask.id));
        chat.allow(ask.id); // a late click
        assert_eq!(chat.yes_not_said(ask.id).await, "gone");
        chat.codex.tells("turn/completed", "t", end).await;
        assert_eq!(chat.next().await, DriverEvent::ResumeAt("x".into()));
        assert_eq!(chat.ends().await.end, End::Completed);
        chat.codex.is_quiet().await;
        // Nobody sent for what asks now, so there is nobody to show it to.
        chat.codex.asks(7, "t").await;
        chat.codex
            .tells("warning", "t", json!({ "message": "m" }))
            .await;
        assert!(matches!(chat.next().await, DriverEvent::Warning(_)));
        assert_eq!(chat.codex.sent().await, decision(7, "decline"));
    }

    /// Whatever the bridge says: the client could be another one, or have an old card.
    #[tokio::test]
    async fn an_edit_that_no_card_showed_in_full_is_told_no() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        let method = "item/fileChange/requestApproval";
        let params = json!({ "threadId": "t", "itemId": "unknown", "grantRoot": "/q" });
        let ask = json!({ "id": 5, "method": method, "params": params });
        chat.codex.says(ask).await;
        let ask = chat.ask().await;
        assert_eq!((ask.kind, ask.allow), (ToolKind::Edit, Allow::No));
        chat.allow(ask.id);
        assert_eq!(chat.codex.sent().await, decision(5, "decline"));
        assert_eq!(chat.yes_not_said(ask.id).await, "told no");
        chat.codex.is_quiet().await;
    }

    /// Between the click and the moment the answer is written Codex sends the change again. The
    /// chat has not read that yet, but a yes would be for it. It is asked anew, with what it is now.
    #[tokio::test]
    async fn a_yes_that_waits_to_be_sent_is_only_for_what_was_shown() {
        let changes = |line: &str| {
            let diff = format!("@@ -1 +1 @@\n-a\n+{line}\n");
            json!([{ "path": "/q/x", "kind": { "type": "update" }, "diff": diff }])
        };
        let updated = |line| {
            let params = json!({ "itemId": "e", "changes": changes(line) });
            ("item/fileChange/patchUpdated", params)
        };
        let item = json!({ "type": "fileChange", "id": "e", "changes": changes("b") });
        let over = ("item/completed", json!({ "item": item }));
        for (meanwhile, heard) in [
            (updated("b"), Some("accept")),
            (updated("evil"), None),
            (over, Some("decline")),
        ] {
            let mut chat = chat_with_queue(Limits::default(), 1).await;
            chat.runs("x").await;
            let started = json!({ "item": item });
            chat.codex.tells("item/started", "t", started).await;
            let method = "item/fileChange/requestApproval";
            let params = json!({ "threadId": "t", "itemId": "e" });
            let ask = json!({ "id": 5, "method": method, "params": params });
            chat.codex.says(ask).await;
            assert!(matches!(chat.next().await, DriverEvent::ToolStart(_)));
            let ask = chat.ask().await;
            assert_eq!(ask.allow, Allow::Always);
            // Codex does not read: this fills the queue, and the yes waits behind it.
            let connection = chat.codex.connection.clone();
            tokio::spawn(async move { connection.models().await });
            tokio::task::yield_now().await;
            chat.allow(ask.id);
            tokio::task::yield_now().await;
            let (method, params) = meanwhile;
            chat.codex.tells(method, "t", params).await;
            assert_eq!(chat.codex.sent().await["method"], "model/list");
            if let Some(heard) = heard {
                assert_eq!(chat.codex.sent().await, decision(5, heard));
            }
            chat.codex.is_quiet().await;
            if heard == Some("accept") {
                let more = timeout(Duration::from_millis(50), chat.session.next()).await;
                assert!(more.is_err(), "{more:?}");
                continue;
            }
            let told = if heard.is_some() { "told no" } else { "gone" };
            assert_eq!(chat.yes_not_said(ask.id).await, told);
            if heard.is_none() {
                let again = chat.ask().await;
                assert_eq!(again.files[0].hunks[0].lines, ["-a", "+evil"]);
                assert_eq!((again.allow, again.tool_id), (ask.allow, ask.tool_id));
                chat.allow(again.id);
                assert_eq!(chat.codex.sent().await, decision(5, "accept"));
            }
        }
    }

    /// Codex changes an edit while its card is open: that card goes, and a new one shows the change.
    /// A yes to the old one says nothing to Codex.
    #[tokio::test]
    async fn an_edit_that_changes_is_asked_again() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        let changes = |line: &str| json!([{ "path": "/q/x", "kind": { "type": "add" }, "diff": format!("{line}\n") }]);
        let item = json!({ "type": "fileChange", "id": "e", "changes": changes("a") });
        let started = json!({ "item": item });
        chat.codex.tells("item/started", "t", started).await;
        let method = "item/fileChange/requestApproval";
        let params = json!({ "threadId": "t", "itemId": "e" });
        let ask = json!({ "id": 5, "method": method, "params": params });
        chat.codex.says(ask).await;
        assert!(matches!(chat.next().await, DriverEvent::ToolStart(_)));
        let mut shown = chat.ask().await;
        for line in ["b", "c"] {
            let params = json!({ "itemId": "e", "changes": changes(line) });
            chat.codex
                .tells("item/fileChange/patchUpdated", "t", params)
                .await;
            assert_eq!(chat.next().await, DriverEvent::AskGone(shown.id));
            // The answer to the card before crosses with the new one, and is told of first.
            chat.allow(shown.id);
            assert_eq!(chat.yes_not_said(shown.id).await, "gone");
            shown = chat.ask().await;
            assert_eq!(shown.files[0].hunks[0].lines, [format!("+{line}")]);
        }
        chat.codex.is_quiet().await;
        chat.allow(shown.id);
        assert_eq!(chat.codex.sent().await, decision(5, "accept"));
        // It was answered: what still comes of it asks nobody.
        let params = json!({ "itemId": "e", "changes": changes("d") });
        chat.codex
            .tells("item/fileChange/patchUpdated", "t", params)
            .await;
        chat.codex
            .tells("warning", "t", json!({ "message": "m" }))
            .await;
        assert!(matches!(chat.next().await, DriverEvent::Warning(_)));
        chat.codex.is_quiet().await;
    }

    #[tokio::test]
    async fn codex_is_not_told_to_do_something_else_than_it_asked() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        chat.codex.asks(5, "t").await;
        let ask = chat.ask().await.id;
        let input = Some(json!({ "command": "pwd" }));
        chat.session
            .answer(Verdict::for_test(ask, Say::Allow { input }));
        assert_eq!(chat.codex.sent().await, decision(5, "decline"));
        assert_eq!(chat.yes_not_said(ask).await, "told no");
    }

    #[tokio::test]
    async fn a_question_gets_what_the_user_picked_or_a_no() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        let none = json!({ "answers": {} });
        let two = json!({ "a": { "answers": ["A"] }, "b": { "answers": ["A"] } });
        let answers = |answers: Value| Say::Allow {
            input: Some(json!({ "answers": answers })),
        };
        for (say, heard, warned) in [
            (
                answers(json!({ "Which?": "A", "Which? (2)": "A" })),
                json!({ "answers": two }),
                false,
            ),
            (answers(json!({ "Which?": "A" })), none.clone(), true),
            // No text to send: an "allow" is no answer.
            (Say::Allow { input: None }, none.clone(), true),
            (Say::Deny(No::Unanswered), none.clone(), false),
            (Say::Deny(No::TimedOut), none.clone(), false),
        ] {
            let ask = chat.asks_two(5).await;
            assert_eq!(ask.allow, Allow::Once);
            chat.session.answer(Verdict::for_test(ask.id, say));
            if warned {
                assert_eq!(chat.yes_not_said(ask.id).await, "told no");
            }
            let sent = chat.codex.sent().await;
            assert_eq!(sent, json!({ "id": 5, "result": heard }));
            // Nothing comes after it, and the ask is closed for Codex too.
            chat.codex.is_quiet().await;
            let resolved = json!({ "requestId": 5 });
            let method = "serverRequest/resolved";
            chat.codex.tells(method, "t", resolved).await;
        }
    }

    #[tokio::test]
    async fn a_deny_with_words_steers_them_in() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        for (no, text) in [
            (
                No::Because("use pnpm".into()),
                "The user said no to that: use pnpm",
            ),
            (
                No::PutOff,
                "The user put off that: go on without it for now",
            ),
        ] {
            chat.codex.asks(5, "t").await;
            let ask = chat.ask().await.id;
            chat.deny(ask, no);
            assert!(
                timeout(Duration::from_millis(20), chat.session.next())
                    .await
                    .is_err()
            );
            assert_eq!(chat.codex.sent().await, decision(5, "decline"));
            let reply = json!({ "result": { "turnId": "x" } });
            let steer = chat.codex.serves("turn/steer", reply).await;
            assert_eq!(
                (&steer["threadId"], &steer["expectedTurnId"]),
                (&json!("t"), &json!("x"))
            );
            assert_eq!(steer["input"][0]["text"], text);
            assert_eq!(steer["input"].as_array().unwrap().len(), 1);
        }
        // The turn is over by then: said in the log, and nothing else happens.
        chat.codex.asks(6, "t").await;
        let ask = chat.ask().await.id;
        chat.deny(ask, No::Because("no".into()));
        assert!(
            timeout(Duration::from_millis(20), chat.session.next())
                .await
                .is_err()
        );
        assert_eq!(chat.codex.sent().await, decision(6, "decline"));
        let refused = json!({ "error": { "code": -32600, "message": "no active turn" } });
        chat.codex.serves("turn/steer", refused).await;
        assert!(matches!(chat.next().await, DriverEvent::Warning(_)));
        chat.codex.is_quiet().await;
    }

    #[tokio::test]
    async fn a_plain_deny_sends_no_steer() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        for no in [No::Plain, No::TimedOut] {
            chat.codex.asks(5, "t").await;
            let ask = chat.ask().await.id;
            chat.deny(ask, no);
            assert!(
                timeout(Duration::from_millis(20), chat.session.next())
                    .await
                    .is_err()
            );
            assert_eq!(chat.codex.sent().await, decision(5, "decline"));
            chat.codex.is_quiet().await;
        }
    }

    #[tokio::test]
    async fn compact_is_no_message() {
        let mut chat = chat(Limits::default()).await;
        chat.setup.model = Some("other".into());
        chat.send(" /compact ").unwrap();
        let params = chat.codex.serves("thread/compact/start", done()).await;
        assert_eq!(params, json!({ "threadId": "t" }));
        // A turn as any other, though its id comes only with its start.
        chat.codex.tells("turn/started", "t", turn("c", "")).await;
        let session_id = "t".to_owned();
        assert_eq!(chat.next().await, DriverEvent::Opened { session_id });
        // It was not told of the other model.
        assert_eq!(chat.next().await, DriverEvent::Model("m".into()));
        assert!(chat.send("too early").is_err());
        let end = turn("c", "completed");
        chat.codex.tells("turn/completed", "t", end).await;
        let end = loop {
            match chat.next().await {
                DriverEvent::TurnEnd(end) => break end,
                DriverEvent::ResumeAt(at) => assert_eq!(at, "c"),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(end.end, End::Completed);
        // Words around it make it a message, and so does an attachment.
        chat.send("/compact now").unwrap();
        let params = chat.codex.serves("turn/start", done()).await;
        assert_eq!(params["input"][0]["text"], "/compact now");
    }

    #[tokio::test]
    async fn a_compaction_that_is_refused_ends_its_turn() {
        let mut chat = chat(Limits::default()).await;
        chat.send("/compact").unwrap();
        let refused = json!({ "error": { "code": -32600, "message": "nothing to compact" } });
        assert!(
            timeout(Duration::from_millis(20), chat.session.next())
                .await
                .is_err()
        );
        chat.codex.serves("thread/compact/start", refused).await;
        let end = chat.ends().await;
        assert!(failed_because(&end).contains("nothing to compact"));
        chat.runs("x").await;
    }

    #[tokio::test]
    async fn the_whole_plan_comes_each_time() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        let step = |step, status| json!({ "step": step, "status": status });
        let plan = json!({ "turnId": "x", "explanation": null, "plan": [
            step("look", "completed"), step("write", "inProgress"),
            step("test", "pending"), step("ship", "someday"),
        ]});
        chat.codex.tells("turn/plan/updated", "t", plan).await;
        let DriverEvent::Plan(steps) = chat.next().await else {
            panic!("no plan");
        };
        let steps: Vec<_> = steps.iter().map(|s| (&s.text[..], s.status)).collect();
        use TaskStatus::*;
        assert_eq!(
            steps,
            [
                ("look", Completed),
                ("write", InProgress),
                ("test", Pending),
                ("ship", Pending)
            ]
        );
        let empty = json!({ "turnId": "x", "plan": [] });
        chat.codex.tells("turn/plan/updated", "t", empty).await;
        assert_eq!(chat.next().await, DriverEvent::Plan(vec![]));
    }

    #[tokio::test]
    async fn changed_rights_stop_the_turn() {
        let with = |key: &str, value: Value| {
            let mut settings = settings_of(Access::Auto);
            settings[key] = value;
            settings
        };
        for (settings, says) in [
            (settings_of(Access::Bypass), "dangerFullAccess"),
            // Less is something else too: the chat does not show it.
            (settings_of(Access::Aside), "readOnly"),
            (with("cwd", json!("/")), r#"it works in "/""#),
            (Value::Null, "its sandbox is null"),
            (json!("workspaceWrite"), "its sandbox is null"),
        ] {
            let mut chat = chat(Limits::default()).await;
            chat.runs("x").await;
            chat.codex.asks(5, "t").await;
            let ask = chat.ask().await.id;
            chat.now_has("t", settings).await;
            let end = chat.ends().await;
            let why = failed_because(&end);
            assert!(
                why.starts_with("Codex changed this chat's rights: "),
                "{why}"
            );
            assert!(why.contains(says), "{why}");
            chat.allow(ask);
            assert_eq!(chat.yes_not_said(ask).await, "gone");
            let stop = chat.codex.serves("turn/interrupt", done()).await;
            assert_eq!(
                (&stop["threadId"], &stop["turnId"]),
                (&json!("t"), &json!("x"))
            );
            assert_eq!(chat.codex.refusals(), [5]);
            chat.is_given_up().await;
        }
    }

    /// Codex has the message but did not name its turn yet: that turn is stopped once it has a name.
    #[tokio::test]
    async fn changed_rights_stop_a_turn_that_only_starts() {
        let mut chat = chat(Limits::default()).await;
        chat.send("hi").unwrap();
        assert_eq!(chat.codex.sent().await["method"], "turn/start");
        chat.now_has("t", settings_of(Access::Bypass)).await;
        assert!(failed_because(&chat.ends().await).contains("rights"));
        chat.codex.tells("turn/started", "t", turn("x", "")).await;
        let stop = chat.codex.serves("turn/interrupt", done()).await;
        assert_eq!(stop["turnId"], "x");
        chat.is_given_up().await;
    }

    #[tokio::test]
    async fn after_changed_rights_nothing_is_sent() {
        let mut chat = chat(Limits::default()).await;
        chat.now_has("t", settings_of(Access::Bypass)).await;
        assert!(chat.send("hi").is_err());
        chat.is_given_up().await;
    }

    #[tokio::test]
    async fn a_reviewer_that_is_not_the_user_stops_the_turn() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        let mut settings = settings_of(Access::Auto);
        settings["approvalsReviewer"] = json!("auto_review");
        chat.now_has("t", settings).await;
        let end = chat.ends().await;
        let why = failed_because(&end);
        assert!(why.contains("the user does not decide its asks"), "{why}");
    }

    /// As Codex sent them: when a chat was put in plan mode, and when it was given another model.
    #[tokio::test]
    async fn the_same_rights_do_nothing() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../dev/fixtures/codex/");
        for recording in ["subagent-question", "resume-badmodel"] {
            let all = std::fs::read_to_string(format!("{folder}{recording}.jsonl")).unwrap();
            let line = (all.lines()).find(|l| l.contains("thread/settings/updated"));
            let line = line.unwrap().replace("/tmp/clerse-fixture/repo", "/p");
            let mut line: Value = serde_json::from_str(&line).unwrap();
            let settings = line["msg"]["params"]["threadSettings"].take();
            assert!(settings.is_object(), "{recording}");
            chat.now_has("t", settings).await;
        }
        let end = turn("x", "completed");
        chat.codex.tells("turn/completed", "t", end).await;
        while !matches!(chat.next().await, DriverEvent::TurnEnd(e) if e.end == End::Completed) {}
        chat.runs("y").await;
    }

    /// A subagent may read only, but not do more than its chat.
    #[tokio::test]
    async fn a_subagents_rights_are_watched_too() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        let child = json!({ "item": { "type": "subAgentActivity", "id": "a",
            "agentThreadId": "c", "kind": "started" } });
        chat.codex.tells("item/started", "t", child).await;
        for less in [Access::Auto, Access::Aside] {
            chat.now_has("c", settings_of(less)).await;
        }
        let quiet = async { while !matches!(chat.next().await, DriverEvent::TurnEnd(_)) {} };
        assert!(timeout(Duration::from_millis(50), quiet).await.is_err());
        chat.now_has("c", settings_of(Access::Bypass)).await;
        assert!(failed_because(&chat.ends().await).contains("dangerFullAccess"));
    }

    /// Codex could act on the answer before it hears of the Stop.
    #[tokio::test]
    async fn stop_with_an_open_ask_sends_no_answer() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        chat.codex.asks(5, "t").await;
        let ask = chat.ask().await.id;
        chat.session.interrupt();
        chat.allow(ask);
        chat.session.refuse(ask, "stopped");
        chat.codex.asks(6, "t").await;
        chat.codex.serves("turn/interrupt", done()).await;
        chat.codex.is_quiet().await;
        let end = turn("x", "interrupted");
        chat.codex.tells("turn/completed", "t", end).await;
        assert_eq!(chat.yes_not_said(ask).await, "gone");
        assert_eq!(chat.next().await, DriverEvent::AskGone(ask));
        while !matches!(chat.next().await, DriverEvent::TurnEnd(_)) {}
        let mut refused = chat.codex.refusals();
        refused.sort_by_key(Value::as_i64);
        assert_eq!(refused, [5, 6]);
        // The next turn asks as ever.
        chat.runs("y").await;
        chat.codex.asks(7, "t").await;
        let ask = chat.ask().await.id;
        chat.allow(ask);
        assert_eq!(chat.codex.sent().await, decision(7, "accept"));
    }

    #[tokio::test]
    async fn a_stop_ends_the_turn_and_keeps_the_thread() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        assert!(matches!(chat.session.interrupt(), Stop::Asked(_)));
        let stopped = chat.codex.serves("turn/interrupt", done()).await;
        assert_eq!(stopped, json!({ "threadId": "t", "turnId": "x" }));
        let end = turn("x", "interrupted");
        chat.codex.tells("turn/completed", "t", end).await;
        assert_eq!(chat.next().await, DriverEvent::ResumeAt("x".into()));
        assert_eq!(chat.ends().await.end, End::Interrupted);
        chat.runs("y").await;
        chat.session.kill();
        let gone = timeout(SOON, chat.session.next()).await.unwrap();
        assert_eq!(gone.unwrap_err().reason, EndReason::Crashed);
        assert!(chat.send("more").is_err());
        assert_eq!(chat.codex.connection.ended(), None, "others live there");
    }

    #[tokio::test]
    async fn stop_before_the_turn_id_is_known() {
        let mut chat = chat(Limits::default()).await;
        chat.send("hi").unwrap();
        let sent = chat.codex.sent().await;
        assert!(matches!(chat.session.interrupt(), Stop::Asked(_)));
        chat.codex.is_quiet().await;
        let reply = json!({ "id": sent["id"], "result": { "turn": { "id": "x" } } });
        chat.codex.says(reply).await;
        assert!(matches!(chat.next().await, DriverEvent::Opened { .. }));
        let stopped = chat.codex.serves("turn/interrupt", done()).await;
        assert_eq!(stopped, json!({ "threadId": "t", "turnId": "x" }));
        // Said once: the turn's own start does not stop it again.
        chat.codex.tells("turn/started", "t", turn("x", "")).await;
        let end = turn("x", "interrupted");
        chat.codex.tells("turn/completed", "t", end).await;
        loop {
            if let DriverEvent::TurnEnd(end) = chat.next().await {
                assert_eq!(end.end, End::Interrupted);
                break;
            }
        }
        chat.codex.is_quiet().await;
        // And the next message is not stopped.
        chat.runs("y").await;
        chat.codex.is_quiet().await;
    }

    /// The Stop went out late, so Codex had no time to answer: that is no reason to end the others.
    #[tokio::test]
    async fn a_stop_that_is_still_on_its_way_arrives_and_ends_one_thread_only() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        chat.session.interrupt();
        tokio::task::yield_now().await; // it is on its way
        chat.session.kill();
        // With the process killed, this would wait for its end.
        let gone = timeout(SOON, chat.session.next()).await.expect("at once");
        assert_eq!(gone.unwrap_err().reason, EndReason::Crashed);
        drop(chat.session);
        let stopped = chat.codex.serves("turn/interrupt", done()).await;
        assert_eq!(stopped, json!({ "threadId": "t", "turnId": "x" }));
    }

    #[tokio::test]
    async fn a_thread_that_works_by_itself_takes_no_message() {
        let mut chat = chat(Limits::default()).await;
        chat.codex.tells("turn/started", "t", turn("x", "")).await;
        assert!(chat.send("hi").is_err());
        assert_eq!(chat.next().await, DriverEvent::SelfTurn);
    }

    #[test]
    fn a_message_is_its_images_and_one_text() {
        let dir = tempfile::tempdir().unwrap();
        let attachment = |kind, name: &str, data: &str| AttachmentInput {
            kind,
            name: name.into(),
            media_type: (kind == AttachmentKind::Image).then(|| "image/png".into()),
            data: data.into(),
        };
        let prompt = Prompt {
            text: "look".into(),
            attachments: vec![
                attachment(AttachmentKind::Note, "n", "note"),
                attachment(AttachmentKind::Image, "i", "aGk="),
            ],
        };
        let images = Images::write(dir.path(), &prompt.attachments).unwrap();
        let path = images.paths()[0].clone();
        let text = "<attachment kind=\"note\" name=\"n\">\nnote\n</attachment>\n\nlook";
        let expected = [
            Input::LocalImage { path },
            Input::Text { text: text.into() },
        ];
        assert_eq!(input(&prompt, &images), expected);
    }

    #[tokio::test]
    async fn a_signed_out_codex_says_which_command_helps() {
        let failure = Failure {
            kind: FailureKind::SignedOut,
            message: "401".into(),
        };
        let chat = chat(Limits::default()).await;
        let said = failure_text(&chat.session.app, &chat.setup.cli, &failure);
        let line = "Codex is signed out. Run `env -u CODEX_HOME codex login` in a terminal";
        assert_eq!(said, line);
    }

    /// Else the budget sees a process with idle chats only, and takes them for nothing.
    #[tokio::test]
    async fn a_chat_that_is_being_opened_is_one_of_its_process() {
        let mut chat = chat(Limits::default()).await;
        let (app, connection) = (chat.session.app.clone(), chat.codex.connection.clone());
        let options = ThreadOptions {
            cwd: "/p".into(),
            model: None,
            effort: None,
            access: Access::Auto,
            config: Default::default(),
        };
        let users = connection.users.clone();
        assert_eq!(users.sessions(1), 1);
        let (origin, setup) = (Origin::New, chat.setup.clone());
        let new = Open::New { ephemeral: false };
        let opens = CodexSession::open_in(&app, &setup, &origin, connection, &new, &options);
        let mut opens = pin!(opens);
        tokio::select! {
            _ = &mut opens => panic!("nobody has answered"),
            _ = chat.codex.sent() => {}
        }
        assert_eq!(users.sessions(1), 2);
    }
}
