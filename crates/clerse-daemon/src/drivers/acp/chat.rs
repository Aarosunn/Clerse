//! A conversation with Antigravity: a session in the process that all chats of its account share
//! (ADR 0035). Nothing here waits for agy but [`Session::next`]. The mode is set, and read back,
//! before every message: none goes to a session that may do more than the user picked.

use super::asks::present;
use super::command::Launch;
use super::connection::{AskNumber, Connection, Error, SessionEnd};
use super::session::Session as Conversation;
use super::shared::NAME;
use super::translate::{self, AskKind, Event, Failure, FailureKind, InputQuestion, Why};
use super::wire::{
    ASK_MODE, Access, Answer, Open, SessionOptions, Settings, is_session_gone, is_signed_out,
    mcp_server,
};
use crate::App;
use crate::control::permissions::{Say, Verdict};
use crate::data::store::DbResult;
use crate::drivers::codex::asks::{choices, words};
use crate::drivers::event::{AskId, ContextNow, DriverEvent, End, ToolEnd, ToolStart, TurnEnd};
use crate::drivers::rpc::event::usage;
use crate::drivers::{
    Gone, NotOpen, NotSent, Origin, Prompt, Purpose, Session, Setup, Stop, Users,
};
use crate::features::accounts::{self, Cli};
use crate::features::agent_tools::{self, Given};
use crate::features::attachments::text_block;
use crate::features::figures::HOW_TO_DRAW;
use crate::features::spawned::Calls;
use clerse_protocol::{
    AttachmentInput, AttachmentKind, EndReason, NodeId, PermissionMode, Role, ToolKind,
};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Waker};
use std::time::Duration;
use tokio::task::JoinSet;

const STOP_LIMIT: Duration = Duration::from_secs(6);
const GONE: &str = "Antigravity no longer asked this";
const AT_THE_END: &str = "end";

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
    Idle,
    Starting,
    Running,
}

enum Done {
    Sent(Result<Settings, Error>),
    Answered(Option<String>),
    Said {
        tool_id: Option<String>,
    },
    NotSaid {
        ask: AskId,
        told_no: bool,
        why: String,
    },
    Interrupted {
        n: u64,
        reply: Result<(), Error>,
    },
}

struct Asked {
    number: AskNumber,
    tool_id: Option<String>,
    questions: Option<Vec<InputQuestion>>,
}

pub(crate) struct AcpSession {
    app: Arc<App>,
    cli: Cli,
    launch: Launch,
    options: SessionOptions,
    conversation: Option<Conversation>,
    session_id: String,
    settings: Settings,
    default: (Option<String>, Option<String>),
    effort_named: bool,
    phase: Phase,
    sent: u64,
    fresh: Option<bool>,
    tells_of_figures: bool,
    tells_where_rules_go: bool,
    stop_wanted: bool,
    stopping: bool,
    deaf: bool,
    asks: HashMap<AskId, Asked>,
    mode_rows: usize,
    worked: bool,
    is_command: bool,
    said: String,
    resume_at: Option<String>,
    ready: VecDeque<DriverEvent>,
    gone: Option<Gone>,
    work: JoinSet<Done>,
    connection: Arc<Connection>,
    user: Users,
    agent_tools: Option<Given>,
}

pub(super) fn launch(app: &App, cli: &Cli) -> Launch {
    let mut launch = Launch::new(&cli.bin, &app.data_dir);
    launch.home = cli.config_dir.clone();
    launch
}

impl AcpSession {
    pub(crate) async fn open(
        app: &Arc<App>,
        setup: &Setup,
        origin: &Origin,
    ) -> Result<Self, NotOpen> {
        let cli = &setup.cli;
        let Some(access) = access(&setup.purpose) else {
            return Err(NotOpen::Failed(Gone {
                reason: EndReason::CliError,
                message: format!("{NAME} cannot be used for this: nothing was sent"),
                log: Some(format!("{NAME} cannot be used for this")),
            }));
        };
        let launch = launch(app, cli);
        let agent_tools = agent_tools::give(app, setup);
        let failed = |e: Error| Gone {
            reason: match e {
                Error::Spawn(_) => EndReason::SpawnFailed,
                Error::Closed(_) => EndReason::Crashed,
                _ if is_signed_out(&e) => EndReason::Auth,
                _ => EndReason::CliError,
            },
            message: explain(app, cli, &launch, &e),
            log: Some(e.for_log(NAME)),
        };
        let options = SessionOptions {
            cwd: setup.cwd().into(),
            also_in: setup.folders.also_in(cli.driver)?,
            model: None,
            effort: None,
            access,
            mcp_servers: (agent_tools.iter())
                .map(|given| mcp_server(agent_tools::SERVER, &given.server()))
                .collect(),
        };
        let connection = (app.agy.get(&launch).await).map_err(failed)?;
        if let Some(given) = &agent_tools {
            connection.never_tells(given.secret());
        }
        let user = connection.users.clone();
        let open = opening(app, &connection, &options, origin).await?;
        let was_told = match origin {
            Origin::New | Origin::Fork { .. } => false,
            Origin::Continue {
                session_id, after, ..
            } => heard_a_message(app, *after, session_id),
        };
        let mut session = Self {
            app: app.clone(),
            cli: cli.clone(),
            launch: launch.clone(),
            options,
            conversation: None,
            session_id: String::new(),
            settings: Settings::default(),
            default: (None, None),
            effort_named: false,
            phase: Phase::Idle,
            sent: 0,
            fresh: Some(matches!(origin, Origin::Continue { .. })),
            tells_of_figures: setup.figures && !was_told && !matches!(open, Open::Fork { .. }),
            tells_where_rules_go: !was_told,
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
            user,
            connection,
            agent_tools: None,
        };
        match Conversation::open(&session.connection, &open, &session.options).await {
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
            Err(e) if is_session_gone(&e) || does_not_go_on(&e) && !is_signed_out(&e) => {
                return Err(NotOpen::SessionGone(app.agy.explain(&launch, &e)));
            }
            Err(e) => return Err(failed(e).into()),
        }
        session.agent_tools = agent_tools;
        Ok(session)
    }

    fn lost(&mut self, why: &'static str) {
        self.finish(End::SessionGone, why.into());
        self.end(EndReason::CliError, why.into(), Some(why.into()));
    }

    async fn read(&mut self) {
        let Some(conversation) = &mut self.conversation else {
            return;
        };
        tokio::select! {
            biased;
            Some(done) = self.work.join_next() => {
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
                    let mode = self.settings.mode.clone().filter(|m| m != ASK_MODE);
                    if let Some(mode) = mode {
                        self.say_stricter(&mode);
                    }
                    self.ready.extend(model.map(DriverEvent::Model));
                }
            }
            Done::Sent(Err(Error::Closed(_))) => {}
            Done::Sent(Err(e)) => {
                let why = explain(&self.app, &self.cli, &self.launch, &e);
                let reason = match is_signed_out(&e) {
                    true => EndReason::Auth,
                    false => EndReason::CliError,
                };
                let log = e.for_log(NAME);
                eprintln!("clerse-daemon: warn: {log}");
                self.fail(reason, why.clone());
                self.end(reason, why, Some(log));
            }
            Done::Answered(Some(warning)) => self.warn(warning),
            Done::Said { tool_id } => {
                if let (Some(calls), Some(tool)) = (self.agent_calls(), tool_id) {
                    calls.confirmed(&tool);
                }
            }
            Done::NotSaid { ask, told_no, why } => {
                (self.ready).push_back(DriverEvent::YesNotSaid { ask, told_no, why });
            }
            Done::Interrupted { n, reply: Err(e) } if n == self.sent => {
                self.deaf |= matches!(e, Error::TimedOut { .. });
                self.warn(format!("{NAME} did not take a Stop: {}", e.for_log(NAME)));
            }
            Done::Answered(None) | Done::Interrupted { .. } => {}
        }
    }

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

    fn fail(&mut self, reason: EndReason, message: String) {
        let end = End::Failed {
            reason,
            api_status: None,
            message: message.clone(),
            log: None,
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
            whole: None,
            is_error: false,
            files: Vec::new(),
        }));
    }

    fn warn(&mut self, text: String) {
        self.ready.push_back(DriverEvent::Warning(text));
    }

    fn over(&mut self, end: SessionEnd) {
        let (reason, message, log) = match end {
            SessionEnd::Closed(exit) => {
                let e = Error::Closed(exit);
                let why = self.app.agy.explain(&self.launch, &e);
                (EndReason::Crashed, why, Some(e.for_log(NAME)))
            }
            SessionEnd::TooSlow => (
                EndReason::Internal,
                format!("Clerse read too slowly what {NAME} said"),
                None,
            ),
            SessionEnd::Replaced => (
                EndReason::Internal,
                "this conversation was opened again elsewhere in Clerse".into(),
                None,
            ),
        };
        self.end(reason, message, log);
    }

    fn end(&mut self, reason: EndReason, message: String, log: Option<String>) {
        self.gone.get_or_insert(Gone {
            reason,
            message,
            log,
        });
        self.conversation = None;
        self.agent_tools = None;
        self.work = JoinSet::new();
        self.asks.clear();
    }

    fn free(&mut self) -> bool {
        let mut now = Context::from_waker(Waker::noop());
        while self.gone.is_none() && pin!(self.read()).poll(&mut now).is_ready() {}
        self.gone.is_none()
            && self.phase == Phase::Idle
            && self.connection.ended().is_none()
            && !self.ready.contains(&DriverEvent::SelfTurn)
    }

    fn tell(&mut self, event: Event) {
        self.worked |= matches!(
            event,
            Event::Thinking(_) | Event::ToolStart(_) | Event::Ask(_) | Event::Plan(_)
        );
        let event = match event {
            Event::TurnStart { .. } => return self.started(),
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
            Event::ToolStart(tool) => {
                let ours = agent_tools::ours(&tool.name);
                let row = ours.and_then(|ours| agent_tools::row(ours, &tool.input));
                let (name, kind, input) = match row {
                    Some((name, kind, input)) => (name.into(), kind, input),
                    None => (tool.name, tool.kind, tool.input),
                };
                DriverEvent::ToolStart(ToolStart {
                    id: tool.id,
                    name,
                    kind,
                    input,
                })
            }
            Event::ToolOutput { id, text } => DriverEvent::ToolOutput { id, text },
            Event::ToolEnd(tool) => {
                let (output, is_error) = tool.result();
                DriverEvent::ToolEnd(ToolEnd {
                    stopped: tool.stopped(),
                    whole: tool.whole_result(),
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
                    return;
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
            Event::Warning(Some(kind)) => {
                DriverEvent::Warning(format!("{NAME}: an earlier message failed: {kind:?}"))
            }
            Event::ResumeAt(at) => {
                self.resume_at = Some(at);
                return;
            }
            Event::TurnEnd { end, tokens, .. } => {
                self.worked |= tokens.is_some();
                return self.turn_end(end, tokens.map_or_default(usage));
            }
            Event::Warning(None)
            | Event::Retrying(_)
            | Event::Plan(_)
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

    fn mode(&mut self, mode: String) {
        if self.options.access.covers(&mode) {
            if self.settings.mode.as_ref() != Some(&mode) {
                self.say_stricter(&mode);
            }
            self.settings.mode = Some(mode);
            return;
        }
        let why = format!("{NAME} went into its mode {mode:?}, which was not picked: stopped");
        let log = format!("{NAME} went into a mode that was not picked");
        if self.phase != Phase::Idle {
            eprintln!("clerse-daemon: warn: {log}");
            self.fail(EndReason::CliError, why.clone());
        }
        self.end(EndReason::CliError, why, Some(log));
    }

    fn ask(&mut self, ask: translate::Ask) {
        if self.stopping {
            return;
        }
        let id = AskId::next();
        let questions = match &ask.what {
            AskKind::Question(questions) => Some(questions.clone()),
            _ => None,
        };
        let asked = Asked {
            number: ask.id,
            tool_id: ask.tool_id.clone(),
            questions,
        };
        self.asks.insert(id, asked);
        let folder = self.options.cwd.to_string_lossy();
        (self.ready).push_back(DriverEvent::Ask(present(id, ask, &folder)));
    }

    fn turn_end(&mut self, end: translate::TurnEnd, usage: Value) {
        if self.phase == Phase::Idle {
            return;
        }
        let at = (self.resume_at.take()).unwrap_or_else(|| AT_THE_END.into());
        let mut text = std::mem::take(&mut self.said);
        let end = match end {
            translate::TurnEnd::Completed if self.nobody_answered() => {
                translate::TurnEnd::Failed(Failure {
                    kind: translate::unanswered_kind(&text),
                    message: Why::Theirs(text.trim().into()),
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
                text = match (failure.kind, failure.message) {
                    (FailureKind::SignedOut, _) => signed_out(&self.app, &self.cli),
                    (_, Why::Theirs(text)) if !text.is_empty() => text,
                    (_, message) => {
                        let why = match message {
                            Why::Ours(why) => why,
                            Why::Theirs(_) => "Antigravity failed and did not say why",
                        };
                        eprintln!("clerse-daemon: warn: {why}");
                        why.into()
                    }
                };
                End::Failed {
                    reason: failure.kind.end_reason(),
                    api_status: None,
                    message: text.clone(),
                    log: None,
                }
            }
        };
        self.turn_over(end, text, usage);
    }

    fn nobody_answered(&self) -> bool {
        self.connection.agent().counts_turns && !self.worked && !self.is_command
    }

    fn reply(&mut self, ask: AskId, answer: Answer, words: Option<String>) {
        let (Some(asked), Some(conversation)) = (self.asks.remove(&ask), &mut self.conversation)
        else {
            return;
        };
        let tool_id = asked.tool_id;
        let mut say = |answer| conversation.answer(&self.connection, asked.number, answer);
        let (is_no, no) = (answer == Answer::Deny, say(Answer::Deny));
        let said = say(answer);
        let (connection, session) = (self.connection.clone(), self.session_id.clone());
        self.work.spawn(async move {
            let is_over = |e: &Error| matches!(e, Error::AskGone | Error::Closed(_));
            if is_no {
                let unheard = match words {
                    Some(text) => connection.steer(&session, &text).await.err(),
                    None => None,
                };
                return Done::Answered(match (no.await, unheard) {
                    (Err(e), _) if !is_over(&e) => {
                        Some(format!("{NAME} could not take a no: {}", e.for_log(NAME)))
                    }
                    (Ok(()), Some(e)) => Some(format!(
                        "{NAME} did not hear why the user said no: {}",
                        e.for_log(NAME)
                    )),
                    _ => None,
                });
            }
            let (told_no, why) = match said.await {
                Ok(()) => return Done::Said { tool_id },
                Err(e) if is_over(&e) => (false, GONE.to_owned()),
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
            if self.gone.is_some() || self.connection.ended().is_some() {
                return Err(NotSent);
            }
            match self.fresh {
                Some(false) => {}
                Some(true) => {
                    self.ready.clear();
                    self.lost("something still runs in this conversation");
                    return Err(NotSent);
                }
                None => return Err(NotSent),
            }
        }
        self.fresh = None;
        (self.ready).retain(|e| matches!(e, DriverEvent::YesNotSaid { .. }));
        self.said.clear();
        self.resume_at = None;
        (self.stop_wanted, self.stopping, self.deaf) = (false, false, false);
        self.phase = Phase::Starting;
        self.sent += 1;
        let (model, effort) = self.default.clone();
        self.effort_named |= setup.effort.is_some();
        let effort = effort.filter(|_| self.effort_named);
        self.options.model = setup.model.clone().or(model);
        self.options.effort = setup.effort.clone().or(effort);
        let options = self.options.clone();
        let (connection, session) = (self.connection.clone(), self.session_id.clone());
        let text = text(prompt);
        (self.worked, self.is_command) = (false, text.starts_with('/'));
        let (mut before, mut after) = (None, None);
        if !self.is_command {
            before = std::mem::take(&mut self.tells_where_rules_go)
                .then(|| setup.folders.where_rules_go())
                .flatten()
                .map(|line| from_the_app("where new rules go", line));
            after = std::mem::take(&mut self.tells_of_figures)
                .then(|| from_the_app("figures", HOW_TO_DRAW.into()));
        }
        let now = self.settings.clone();
        self.work.spawn(async move {
            let sent = async {
                let now = connection.configure(&session, now, &options).await?;
                let texts = [before.as_deref(), Some(&text), after.as_deref()];
                let texts: Vec<_> = texts.into_iter().flatten().collect();
                connection.prompt(&session, &texts).await?;
                Ok(now)
            };
            Done::Sent(sent.await)
        });
        Ok(())
    }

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
            self.reply(ask, Answer::Deny, None);
        }
    }

    fn interrupt(&mut self) -> Stop {
        self.stopping = true;
        self.stop();
        Stop::Asked(STOP_LIMIT)
    }

    fn stop_task(&mut self, _task: &str) {}

    fn kill(&mut self) {
        self.ready.clear();
        if self.deaf && self.gone.is_none() {
            self.connection.kill();
            return;
        }
        let why = format!("this {NAME} conversation was ended");
        self.end(EndReason::Crashed, why.clone(), Some(why));
    }

    fn fits(was: &Setup, wanted: &Setup) -> bool {
        was.cli == wanted.cli
            && was.purpose == wanted.purpose
            && was.agent_tools == wanted.agent_tools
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

fn explain(app: &App, cli: &Cli, launch: &Launch, error: &Error) -> String {
    match is_signed_out(error) {
        true => signed_out(app, cli),
        false => app.agy.explain(launch, error),
    }
}

pub(super) fn signed_out(app: &App, cli: &Cli) -> String {
    let run = accounts::sign_in_line(app, cli);
    format!("{NAME} is signed out. Run `{run}` in a terminal and sign in there")
}

async fn opening(
    app: &App,
    connection: &Connection,
    options: &SessionOptions,
    origin: &Origin,
) -> Result<Open, NotOpen> {
    let agent = connection.agent();
    if !options.also_in.is_empty() && !agent.additional_directories {
        return Err(NotOpen::Failed(Gone {
            reason: EndReason::CliError,
            message: format!(
                "{NAME} {} can work in one folder only, but this chat also has {}. Nothing was \
                 sent. Update {NAME}, or pick another account, then send again.",
                agent.version,
                options.also_in.join(", ")
            ),
            log: Some("it takes no additionalDirectories".into()),
        }));
    }
    let gone = |why: &str| {
        let which = format!("{NAME} {}", agent.version);
        Err(NotOpen::SessionGone(format!("{which} {why}")))
    };
    match origin {
        Origin::New => Ok(Open::New),
        Origin::Fork {
            session_id,
            moves: true,
            ..
        } if agent.fork => Ok(Open::Fork {
            session_id: session_id.clone(),
        }),
        Origin::Fork { .. } => gone("makes no copy of this conversation"),
        Origin::Continue { .. } if !agent.resume => gone("cannot go on with a chat"),
        Origin::Continue {
            session_id, after, ..
        } => {
            let parked_is_ended = || app.live.end_resting(|tip| tip == *after);
            if connection.has_open(session_id) && !parked_is_ended() {
                return gone("goes on with this conversation in another chat");
            }
            if !connection.has_left(session_id).await {
                return gone("did not close this conversation");
            }
            Ok(Open::Resume {
                session_id: session_id.clone(),
            })
        }
    }
}

fn does_not_go_on(e: &Error) -> bool {
    matches!(
        e,
        Error::Refused {
            method: "session/resume" | "session/fork",
            ..
        } | Error::BadReply {
            method: "session/fork"
        }
    )
}

pub(super) fn heard_a_message(app: &App, reply: NodeId, session: &str) -> bool {
    let look = || -> DbResult<bool> {
        let mut was_replayed = false;
        for step in app.store.context(reply)?.iter().rev() {
            let Some(node) = app.store.get_node(step.id)? else {
                return Ok(true);
            };
            let is_command = || {
                let c = &node.content;
                c.text.starts_with('/') && c.attachments.is_empty() && c.written_by.is_none()
            };
            match node.role {
                Role::Assistant if node.claude_session_id.as_deref() != Some(session) => break,
                Role::Assistant => was_replayed = node.content.replayed.is_some(),
                Role::User if was_replayed || !is_command() => return Ok(true),
                Role::User | Role::Unknown => {}
            }
        }
        Ok(false)
    };
    look().unwrap_or_else(|e| {
        eprintln!("clerse-daemon: node {reply}: what {NAME} was told is not known: {e}");
        true
    })
}

fn from_the_app(about: &str, says: String) -> String {
    text_block(&AttachmentInput {
        kind: AttachmentKind::Note,
        name: format!("Not from the user, but from the app: {about}"),
        media_type: None,
        data: says,
    })
}

fn text(prompt: &Prompt) -> String {
    let texts = (prompt.attachments.iter()).filter(|a| a.kind != AttachmentKind::Image);
    let mut texts: Vec<_> = texts.map(text_block).collect();
    texts.push(prompt.text.whole());
    texts.join("\n\n")
}
