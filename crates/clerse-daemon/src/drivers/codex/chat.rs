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

use super::asks;
use super::command::Launch;
use super::connection::{AskNumber, Connection, Error, Limits, ThreadEnd};
use super::images::Images;
use super::session::Session as Thread;
use super::translate::{self, Event, Failure, FailureKind, usage};
use super::wire::{Access, Answer, Input, Open, ThreadOptions, TurnStart};
use crate::App;
use crate::control::permissions::Verdict;
use crate::drivers::event::{
    AgentLine, AskId, ContextNow, DriverEvent, End, SubagentToolUseLine, TaskStartedLine, ToolEnd,
    ToolStart, TurnEnd,
};
use crate::drivers::{Gone, NotSent, Origin, Prompt, Purpose, Session, Setup, Stop};
use crate::features::accounts::Cli;
use crate::features::attachments::text_block;
use clerse_protocol::{AttachmentKind, EndReason, PermissionMode, ToolKind};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Waker};
use std::time::Duration;
use tokio::task::JoinSet;

/// How long a turn may take to end after a Stop: a little more than the request itself may take
/// ([`Limits::stop`]).
const STOP_LIMIT: Duration = Duration::from_secs(6);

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
        Purpose::Aside | Purpose::Describe => Access::Aside,
    }
}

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
    /// Of message number `n`.
    Started {
        n: u64,
        reply: Result<String, Error>,
    },
    Denied(Result<(), Error>),
    Interrupted(Result<(), Error>),
    Asked,
}

pub(crate) struct CodexSession {
    app: Arc<App>,
    cli: Cli,
    /// `None` once the conversation is over. Dropping it stops what runs in the thread and refuses
    /// its asks.
    thread: Option<Thread>,
    thread_id: String,
    /// The model that answers, as far as we were told.
    model: Option<String>,
    phase: Phase,
    /// How many messages were sent: an old reply must not pass for the last one's.
    sent: u64,
    /// The user stopped a turn whose id is not known yet: it is stopped once it is.
    stop_wanted: bool,
    /// Codex did not answer a Stop in time.
    deaf: bool,
    /// The asks nobody has answered.
    asks: HashMap<AskId, AskNumber>,
    /// The last message of the turn so far.
    said: String,
    /// Those of the running turn.
    images: Images,
    /// What Codex said and nobody has taken yet.
    ready: VecDeque<DriverEvent>,
    gone: Option<Gone>,
    work: JoinSet<Done>,
    /// The chats hold the process: it ends with the last one of them.
    connection: Arc<Connection>,
}

impl CodexSession {
    pub(crate) async fn open(app: &Arc<App>, setup: &Setup, origin: &Origin) -> Result<Self, Gone> {
        if !matches!(setup.purpose, Purpose::Chat { .. }) {
            // Its sandbox does not hold the tools of the user's own MCP servers.
            return Err(Gone {
                reason: EndReason::CliError,
                message: "side questions and descriptions do not work with Codex yet".into(),
            });
        }
        let cli = &setup.cli;
        // A neutral folder: Codex would read the settings of a project there.
        let mut launch = Launch::new(&cli.bin, &app.data_dir);
        launch.home = cli.config_dir.clone();
        let open = match origin {
            Origin::New => Open::New { ephemeral: false },
            Origin::Fork { session_id, at } => Open::Fork {
                thread_id: session_id.clone(),
                last_turn_id: at.clone(),
                ephemeral: false,
            },
        };
        let options = ThreadOptions {
            cwd: setup.cwd.clone(),
            model: setup.model.clone(),
            effort: setup.effort.clone(),
            access: access(&setup.purpose),
            config: Default::default(),
        };
        let failed = |e: Error| not_open(app, cli, &e);
        let connection = (app.codex.get(&launch, Limits::default()).await).map_err(failed)?;
        if let Origin::Fork { at: None, .. } = origin {
            // The whole thread could hold turns that came after the one this chat goes on from.
            let why = "it is not known where in the Codex conversation this chat goes on";
            return Ok(Self::lost(app, cli, connection, why.into()));
        }
        let (opened, thread) = match Thread::open(&connection, &open, &options).await {
            Ok(open) => open,
            // E.g. "no rollout found for thread id ...". Whatever the reason, the history is ours.
            Err(e) if refused_fork(&e) => {
                let why = app.codex.explain(&cli.bin, &e);
                return Ok(Self::lost(app, cli, connection, why));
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
        let mut session = Self::new(app, cli, connection, Some(thread), opened.model);
        let (app, connection) = (app.clone(), session.connection.clone());
        session.work.spawn(async move {
            app.codex.learn_models(&launch, &connection).await;
            Done::Asked
        });
        Ok(session)
    }

    /// A session that is over before it began, and says that the old conversation cannot go on: the
    /// turn runner then sends the history as text to a new one, once.
    fn lost(app: &Arc<App>, cli: &Cli, connection: Arc<Connection>, why: String) -> Self {
        let mut session = Self::new(app, cli, connection, None, None);
        session.finish(End::SessionGone, why.clone());
        session.end(Gone {
            reason: EndReason::CliError,
            message: why,
        });
        session
    }

    fn new(
        app: &Arc<App>,
        cli: &Cli,
        connection: Arc<Connection>,
        thread: Option<Thread>,
        model: Option<String>,
    ) -> Self {
        let thread_id = thread.as_ref().map(Thread::thread_id).unwrap_or_default();
        Self {
            app: app.clone(),
            cli: cli.clone(),
            thread_id: thread_id.to_owned(),
            thread,
            model,
            phase: Phase::Idle,
            sent: 0,
            stop_wanted: false,
            deaf: false,
            asks: HashMap::new(),
            said: String::new(),
            images: Images::default(),
            ready: VecDeque::new(),
            gone: None,
            work: JoinSet::new(),
            connection,
        }
    }

    /// Takes in one thing: a reply, or a word of the thread. Cancel safe.
    async fn read(&mut self) {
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
        }
    }

    fn done(&mut self, done: Done) {
        match done {
            Done::Started { n, reply } if n == self.sent => self.replied(reply),
            Done::Denied(Err(e)) if !matches!(e, Error::AskGone | Error::Closed(_)) => {
                self.warn(format!("Codex could not take a no: {e}"));
            }
            Done::Interrupted(Err(e)) => {
                self.deaf |= matches!(e, Error::TimedOut { .. });
                self.warn(format!("Codex did not take a Stop: {e}"));
            }
            Done::Started { .. } | Done::Denied(_) | Done::Interrupted(Ok(())) | Done::Asked => {}
        }
    }

    /// What Codex answered to the last message.
    fn replied(&mut self, reply: Result<String, Error>) {
        match reply {
            Ok(turn_id) => self.started(turn_id),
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
        self.thread = None;
        if matches!(self.phase, Phase::Running { .. }) {
            // A Stop on its way must arrive: dropping the thread sends no second one.
            self.work.detach_all();
        }
        self.work = JoinSet::new();
        self.images = Images::default();
        self.asks.clear();
    }

    /// Reads what is there already. False: the thread is over, or something of it runs.
    fn free(&mut self) -> bool {
        let mut now = Context::from_waker(Waker::noop());
        while self.gone.is_none() && pin!(self.read()).poll(&mut now).is_ready() {}
        self.gone.is_none()
            && self.phase == Phase::Idle
            && self.connection.ended().is_none()
            && !self.ready.contains(&DriverEvent::SelfTurn)
    }

    /// Tells the daemon what Codex did; `child`: the subagent that did it.
    fn tell(&mut self, event: Event, child: Option<&str>) {
        let event = match event {
            Event::Child { child_id, event } => return self.tell(*event, Some(&child_id)),
            Event::Ask(ask) => {
                let id = AskId::next();
                self.asks.insert(id, ask.id);
                DriverEvent::Ask(asks::present(id, ask, child.map(str::to_owned)))
            }
            Event::AskGone(number) => {
                let open = self.asks.iter().find(|(_, n)| **n == number);
                let Some((&id, _)) = open else {
                    return; // it was answered
                };
                self.asks.remove(&id);
                DriverEvent::AskGone(id)
            }
            Event::ToolStart(tool) if child.is_some() => {
                let agent = child.unwrap_or_default().to_owned();
                DriverEvent::Agent(AgentLine::ToolUse(Box::new(SubagentToolUseLine {
                    parent_tool_use_id: agent.clone(),
                    tool_use_id: tool.id,
                    name: tool.name,
                    input: tool.input,
                    model: None,
                    agent_id: Some(agent),
                    subagent_type: None,
                    task_description: None,
                })))
            }
            // An agent shows which tools it uses. What it says is its call's result.
            _ if child.is_some() => return,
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
                // Of a question that waits for the next message it is empty, and stays so.
                let (output, is_error) = tool.result();
                DriverEvent::ToolEnd(ToolEnd {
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
            Event::Warning(text) => DriverEvent::Warning(text),
            Event::Retrying(failure) => {
                DriverEvent::Warning(format!("Codex tries again: {}", failure.message))
            }
            Event::ResumeAt(turn) => DriverEvent::ResumeAt(turn),
            Event::TurnEnd { end, tokens, .. } => {
                return self.turn_end(end, tokens.map(usage).unwrap_or_default());
            }
            // Codex has no modes and commands to tell, its list of steps is not shown yet, and a
            // compaction shows in the next `Context`.
            Event::Context { max: None, .. }
            | Event::Plan(_)
            | Event::Compacted
            | Event::Mode(_)
            | Event::Commands(_) => return,
        };
        self.ready.push_back(event);
    }

    fn tool_start(&mut self, tool: translate::ToolStart) {
        // The agent's own id, by which its asks name it, is that of its call.
        let agent = (tool.kind == ToolKind::Agent).then(|| TaskStartedLine {
            task_id: Some(tool.id.clone()),
            tool_use_id: Some(tool.id.clone()),
            description: None,
            subagent_type: None,
            task_type: None,
        });
        self.ready.push_back(DriverEvent::ToolStart(ToolStart {
            id: tool.id,
            name: tool.name,
            kind: tool.kind,
            input: tool.input,
        }));
        let line = agent.map(|a| DriverEvent::Agent(AgentLine::Started(a)));
        self.ready.extend(line);
    }

    fn turn_end(&mut self, end: translate::TurnEnd, usage: Value) {
        if !matches!(self.phase, Phase::Starting | Phase::Running { .. }) {
            return; // of a turn nobody sent for, or one that was given up
        }
        self.phase = Phase::Idle;
        self.images = Images::default();
        let mut text = std::mem::take(&mut self.said);
        let end = match end {
            translate::TurnEnd::Completed => End::Completed,
            translate::TurnEnd::Interrupted => End::Interrupted,
            translate::TurnEnd::Failed(failure) => {
                text = failure_text(&self.cli, &failure);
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

    /// The only answer there is so far.
    fn deny(&mut self, ask: AskId) {
        let Some(number) = self.asks.remove(&ask) else {
            return;
        };
        let (connection, thread) = (self.connection.clone(), self.thread_id.clone());
        self.work.spawn(async move {
            Done::Denied(connection.answer(&thread, number, &Answer::Deny).await)
        });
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
        self.ready.clear(); // about the turn before
        self.said.clear();
        (self.stop_wanted, self.deaf) = (false, false);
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
        if setup.model.is_some() {
            self.model = setup.model.clone();
        }
        self.sent += 1;
        self.phase = Phase::Starting;
        let turn = TurnStart {
            thread_id: self.thread_id.clone(),
            input: input(prompt, &self.images),
            model: setup.model.clone(),
            effort: setup.effort.clone(),
            access: None, // the thread has it, and `fits` keeps other modes out
        };
        let (n, connection) = (self.sent, self.connection.clone());
        self.work.spawn(async move {
            Done::Started {
                n,
                reply: connection.start_turn(&turn).await,
            }
        });
        Ok(())
    }

    /// Always a no: every ask went out as one that can only be denied (`asks::present`), and
    /// should the bridge ever say yes to one, Codex does not hear it.
    fn answer(&mut self, verdict: Verdict) {
        self.deny(verdict.ask());
    }

    fn refuse(&mut self, ask: AskId, _why: &str) {
        self.deny(ask); // Codex has no field for a reason
    }

    fn interrupt(&mut self) -> Stop {
        self.stop();
        Stop::Asked(STOP_LIMIT)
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
            && !default_again(&was.model, &wanted.model)
            && !default_again(&was.effort, &wanted.effort)
    }

    fn pid(&self) -> Option<u32> {
        self.connection.pid()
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
fn failure_text(cli: &Cli, failure: &Failure) -> String {
    match failure.kind {
        FailureKind::SignedOut => signed_out(cli.config_dir.as_deref()),
        _ if failure.message.is_empty() => "Codex failed and did not say why".into(),
        _ => failure.message.clone(),
    }
}

fn signed_out(folder: Option<&Path>) -> String {
    let login = match folder {
        Some(folder) => format!("CODEX_HOME='{}' codex login", folder.display()),
        None => "codex login".into(),
    };
    format!("Codex is signed out. Run `{login}` in a terminal")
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
    use super::super::connection::tests::{Played, SOON, done, play, turn};
    use super::*;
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
        let dir = tempfile::tempdir().unwrap();
        let app = App::for_test(Store::open(&dir.path().join("c.db")).unwrap());
        let mut codex = play(limits, 8);
        let thread = Thread::new(codex.opens("t").await);
        let setup = setup(PermissionMode::Auto);
        let connection = codex.connection.clone();
        let model = Some("m".into());
        let session = CodexSession::new(&app, &setup.cli, connection, Some(thread), model);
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

        async fn ends(&mut self) -> TurnEnd {
            match self.next().await {
                DriverEvent::TurnEnd(end) => end,
                other => panic!("{other:?}"),
            }
        }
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
    async fn an_ask_can_only_be_denied_and_only_once() {
        let mut chat = chat(Limits::default()).await;
        chat.runs("x").await;
        chat.codex.asks(5, "t").await;
        let DriverEvent::Ask(ask) = chat.next().await else {
            panic!("an ask");
        };
        assert_eq!(
            (ask.allow, &ask.input["command"]),
            (Allow::No, &json!("ls"))
        );
        chat.session.refuse(ask.id, "no");
        chat.session.refuse(ask.id, "no");
        let end = turn("x", "completed");
        let sent = chat.codex.sent().await;
        assert_eq!(
            sent,
            json!({ "id": 5, "result": { "decision": "decline" } })
        );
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
        chat.codex.tells("turn/completed", "t", end).await;
        let DriverEvent::Ask(ask) = chat.next().await else {
            panic!("another ask");
        };
        assert_eq!(chat.next().await, DriverEvent::AskGone(ask.id));
        assert_eq!(chat.next().await, DriverEvent::ResumeAt("x".into()));
        assert_eq!(chat.ends().await.end, End::Completed);
        chat.codex.is_quiet().await;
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

    #[test]
    fn a_signed_out_codex_says_which_command_helps() {
        let failure = Failure {
            kind: FailureKind::SignedOut,
            message: "401".into(),
        };
        let mut cli = setup(PermissionMode::Auto).cli;
        let plain = "Codex is signed out. Run `codex login` in a terminal";
        assert_eq!(failure_text(&cli, &failure), plain);
        cli.config_dir = Some("/my codex".into());
        let own = "Codex is signed out. Run `CODEX_HOME='/my codex' codex login` in a terminal";
        assert_eq!(failure_text(&cli, &failure), own);
    }
}
