//! DRIVERS: how the daemon talks to a coding agent. One conversation with one CLI is a [`Session`];
//! the daemon holds it as [`AnySession`] and knows no CLI beyond that.
//!
//! What the compiler does not check:
//! - The process gets a clean environment (`process::scrub_inherited_env`, and the CLI's own
//!   `rpc::command::EnvRules`) before anything of ours is set, and its account's settings folder.
//! - The mode comes from [`Purpose::Chat`] and from nowhere else. A side question has none: what it
//!   asks for is refused, and its session gets no flag that allows a tool.
//! - Every ask of the CLI becomes a [`DriverEvent::Ask`], or a no. A yes needs a [`Verdict`], and is
//!   for that one call: never tell a CLI "always".
//! - `next` is cancel safe, and says `Gone` only when the process is reaped or the conversation over.
//! - What the CLI does outside a turn is never text of the last turn. A driver that can end a turn the
//!   CLI started by itself, and keep what runs in the background, does so and says
//!   [`DriverEvent::OwnTurn`]; [`DriverEvent::SelfTurn`] costs the session.
//! - All a CLI leaves running is told as [`DriverEvent::Background`]: a session with something
//!   running is not idle.
//! - Killing a session kills all it started; in a shared process, its neighbours must hear of it.

use crate::App;
use crate::control::permissions::Verdict;
use crate::data::store::ModelList;
use crate::features::accounts::Cli;
use crate::features::spawned::Calls;
use crate::features::{agent_tools, folder};
use clerse_protocol::{
    AttachmentInput, Capabilities, Driver, EndReason, PermissionMode, UsageWindow,
};
use event::{AskId, BackgroundLine, ContextNow, DriverEvent};
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;

pub(crate) mod acp;
pub mod claude;
pub mod codex;
pub(crate) mod event;
#[cfg(test)]
mod harm;
mod json;
pub(crate) mod process;
mod rpc;
#[cfg(test)]
pub(crate) mod script;

pub(crate) fn capabilities(driver: Driver) -> Capabilities {
    match driver {
        Driver::Claude => claude::capabilities(),
        Driver::Codex => codex::capabilities(),
        Driver::Antigravity => acp::capabilities(),
        Driver::Unknown => Capabilities::default(),
    }
}

/// Why `prompt` is not sent to a chat of this CLI: it would be plain text to it.
pub(crate) fn no_command(driver: Driver, prompt: &str) -> Option<String> {
    let first = prompt.split_whitespace().next()?;
    (driver == Driver::Antigravity && first == "/compact")
        .then(|| format!("{first} is not available with Antigravity"))
}

/// Does [`Origin::Fork`] open a copy? If not, only a turn that follows the session's last one may
/// name it (ADR 0035).
pub(crate) fn copies_sessions(driver: Driver) -> bool {
    driver != Driver::Antigravity
}

/// One conversation with a CLI, in a process of its own or in one it shares. It has exactly one
/// owner: the turn that runs in it, else the pool.
pub(crate) trait Session {
    /// Cancel safe. `Gone`: the conversation is over and its process, if it was its own, reaped;
    /// every later call says so again.
    async fn next(&mut self) -> Result<DriverEvent, Gone>;
    /// Starts a turn: one [`DriverEvent::TurnEnd`] follows, or `Gone`. Never called while a turn of
    /// ours runs, and only with a `setup` that fits. `NotSent`: open another session. A new one
    /// always takes its first message.
    fn send(&mut self, prompt: &Prompt, setup: &Setup) -> Result<(), NotSent>;
    /// The only way to say yes, and no driver can make a [`Verdict`]. Nothing is sent for an ask
    /// that is not open any more.
    fn answer(&mut self, verdict: Verdict);
    /// `why` goes to the CLI.
    fn refuse(&mut self, ask: AskId, why: &str);
    /// Asks the CLI to end the running turn; without one, to end the agents that work, after which
    /// nothing wakes it until the next message.
    fn interrupt(&mut self) -> Stop;
    /// Does an agent work in it that an interrupt would end, or is the turn with its report still
    /// to come?
    fn agents_open(&self) -> bool {
        false
    }
    /// Is only the CLI's turn with an agent's report still to come?
    fn report_due(&self) -> bool {
        false
    }
    /// Its process has ended, though what that said last may still be unread. False also where the
    /// driver cannot tell.
    fn has_exited(&mut self) -> bool {
        false
    }
    /// The agents that have ended and whose report the model has not had, by the CLI's ids for them.
    /// Not those the user stopped.
    fn untold(&self) -> Vec<String> {
        vec![]
    }
    /// [`DriverEvent::Background`] says when it has ended.
    fn stop_task(&mut self, task: &str);
    /// At any time, before the first message too; read on for the answer. A driver whose CLI has
    /// none drops the question.
    fn ask(&mut self, _question: Question) {}
    /// Ends all that its turns left running, for a session nobody goes on with, and says what
    /// became of it. A process of its own takes all that with it.
    async fn end_left(&mut self) -> Vec<BackgroundLine> {
        Vec::new()
    }
    /// Does something it left running go on, or may it, when the session is dropped?
    fn leaves(&self) -> bool {
        false
    }
    /// Ends the conversation with everything it started. [`Self::next`] then says `Gone`.
    fn kill(&mut self);
    /// After `Gone`: why the turn it had may still run, in a process that other sessions share.
    fn may_run(&self) -> Option<&'static str> {
        None
    }
    /// As [`Self::kill`], but the CLI may end what it runs itself first.
    async fn close(self)
    where
        Self: Sized,
    {
    }
    /// May an idle session whose last turn ran as `was` run one as `wanted`?
    fn fits(was: &Setup, wanted: &Setup) -> bool;
    /// Sessions in one process have the same.
    fn pid(&self) -> Option<u32>;
    /// The sessions of its process, if that one can have several.
    fn users(&self) -> Option<Users> {
        None
    }
    /// Where its turns note what they call of the agent tools.
    fn agent_calls(&self) -> Option<&Arc<Calls>> {
        None
    }
}

/// The process keeps one, each of its sessions a clone.
#[derive(Clone, Default)]
pub(crate) struct Users(Arc<()>);

impl Users {
    /// `own`: how many clones are not a session, beside the process's.
    pub(crate) fn sessions(&self, own: usize) -> usize {
        Arc::strong_count(&self.0).saturating_sub(1 + own)
    }
}

/// What a CLI can say without a turn, so that it costs nothing. Dropped: there is no answer.
pub(crate) enum Question {
    Usage(oneshot::Sender<Vec<UsageWindow>>),
    /// Not about a turn that begins meanwhile.
    Context(oneshot::Sender<ContextNow>),
    /// Only as the first question of a session opened to be asked.
    Models(oneshot::Sender<ModelList>),
}

pub(crate) enum Stop {
    /// Read on until the turn's end. A CLI that takes longer than this is killed.
    Asked(Duration),
    MustKill,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Setup {
    pub cli: Cli,
    pub cwd: PathBuf,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub purpose: Purpose,
    /// Names what a CLI keeps for a whole chat (Claude's task list).
    pub chat_key: String,
    /// If its driver has a way to give them ([`agent_tools::give`]).
    pub agent_tools: bool,
    /// Those the folder brings along (ADR 0032). Only Claude's driver can leave them out.
    pub own_settings: bool,
}

/// Says who decides about its tools.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Purpose {
    Chat {
        mode: PermissionMode,
    },
    /// ADR 0007: nothing it asks for is ever allowed.
    Aside,
    /// ADR 0014: as [`Self::Aside`], without tools, and nothing is kept.
    Describe,
    /// ADR 0033: it gets no message, so it runs nothing, and nothing is kept.
    Question,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Origin {
    New,
    /// A copy, up to `at` if that is known: two branches would write into one transcript (ADR
    /// 0001). The session itself where [`copies_sessions`] says no.
    Fork {
        session_id: String,
        at: Option<String>,
    },
}

impl Origin {
    pub(crate) fn from(session_id: Option<String>, at: Option<String>) -> Self {
        match session_id {
            Some(session_id) => Origin::Fork { session_id, at },
            None => Origin::New,
        }
    }
}

pub(crate) struct Prompt {
    pub text: String,
    pub attachments: Vec<AttachmentInput>,
}

/// Why there is no session any more, or never was one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Gone {
    pub reason: EndReason,
    pub message: String,
}

pub(crate) fn fits(was: &Setup, wanted: &Setup) -> bool {
    match was.cli.driver {
        Driver::Claude => claude::ClaudeSession::fits(was, wanted),
        Driver::Codex => codex::CodexSession::fits(was, wanted),
        Driver::Antigravity => acp::AcpSession::fits(was, wanted),
        Driver::Unknown => false,
    }
}

#[derive(Debug)]
pub(crate) struct NotSent;

pub(crate) enum AnySession {
    Claude(Box<claude::ClaudeSession>),
    Codex(Box<codex::CodexSession>),
    Acp(Box<acp::AcpSession>),
    #[cfg(test)]
    Script(script::ScriptSession),
}

/// [`ask_all`] with one question.
pub(crate) async fn ask_once<T>(
    app: &Arc<App>,
    setup: &Setup,
    origin: &Origin,
    question: impl FnOnce(oneshot::Sender<T>) -> Question,
) -> Option<T> {
    let (tell, answer) = oneshot::channel();
    let answer = async { answer.await.ok() };
    ask_all(app, setup, origin, [question(tell)], answer).await?
}

/// Asks a CLI started only for that. It is ended as soon as `answers` is through; `None`: it did
/// not start. The caller sets the time limit.
pub(crate) async fn ask_all<T>(
    app: &Arc<App>,
    setup: &Setup,
    origin: &Origin,
    questions: impl IntoIterator<Item = Question>,
    answers: impl Future<Output = T>,
) -> Option<T> {
    let mut session = (AnySession::open(app, setup, origin).await)
        .inspect_err(|gone| eprintln!("clerse-daemon: nobody to ask: {}", gone.message))
        .ok()?;
    for question in questions {
        session.ask(question);
    }
    let read = async move {
        session.ended().await;
        drop(session);
        std::future::pending::<Infallible>().await
    };
    tokio::select! {
        biased;
        said = answers => Some(said),
        never = read => match never {},
    }
}

/// A process that is started in a folder that is gone fails as if its program was missing, and a CLI that
/// starts elsewhere says nothing of the folder.
fn folder_is_there(folder: &Path) -> Result<(), Gone> {
    let shown = folder.display();
    let message = match folder.metadata() {
        Ok(there) if there.is_dir() => return Ok(()),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            format!("The folder {shown} cannot be opened: {e}")
        }
        Ok(_) | Err(_) => format!(
            "The folder {shown} is not there: it was moved, renamed or deleted. Put it back, then \
             send again."
        ),
    };
    Err(Gone {
        reason: EndReason::SpawnFailed,
        message,
    })
}

macro_rules! each {
    ($any:expr, $s:ident => $call:expr) => {
        match $any {
            AnySession::Claude($s) => $call,
            AnySession::Codex($s) => $call,
            AnySession::Acp($s) => $call,
            #[cfg(test)]
            AnySession::Script($s) => $call,
        }
    };
}

impl AnySession {
    /// May wait for the CLI; dropping it ends whatever it had started.
    pub(crate) async fn open(
        app: &Arc<App>,
        setup: &Setup,
        origin: &Origin,
    ) -> Result<AnySession, Gone> {
        folder_is_there(&setup.cwd)?;
        match setup.cli.driver {
            Driver::Claude => {
                let tools = agent_tools::give(app, setup);
                let mut now = setup.clone();
                // Before the look at all that counts: a change after this one is seen by either.
                let held = folder::settings_held(app, &now.cwd);
                if now.own_settings && !folder::still_used(app, &now.cwd, Driver::Claude) {
                    // The user said yes and is waiting for this reply: it does not go on without
                    // them.
                    if matches!(now.purpose, Purpose::Chat { .. }) {
                        return Err(Gone {
                            reason: EndReason::CliError,
                            message: claude::CHANGED_AT_START.into(),
                        });
                    }
                    eprintln!(
                        "clerse-daemon: warn: {}: its Claude settings changed before this start: left out",
                        now.cwd.display()
                    );
                    now.own_settings = false;
                }
                let held = now.own_settings.then(|| Box::new(held) as claude::Held);
                claude::ClaudeSession::open(&now, origin, tools, held)
                    .map(|s| AnySession::Claude(Box::new(s)))
            }
            Driver::Codex => (codex::CodexSession::open(app, setup, origin).await)
                .map(|s| AnySession::Codex(Box::new(s))),
            // A chat of its own may have written there since the message was let through.
            Driver::Antigravity if !folder::still_used(app, &setup.cwd, Driver::Antigravity) => {
                Err(Gone {
                    reason: EndReason::CliError,
                    message:
                        "What Antigravity reads from this folder changed while it was starting, so \
                              nothing was sent. Send again: you are asked about it first."
                            .into(),
                })
            }
            Driver::Antigravity => (acp::AcpSession::open(app, setup, origin).await)
                .map(|s| AnySession::Acp(Box::new(s))),
            Driver::Unknown => Err(Gone {
                reason: EndReason::SpawnFailed,
                message: "this account's CLI cannot run a turn yet".into(),
            }),
        }
    }

    /// Unix ms. Of a Claude: it has the folder's files as they were then.
    pub(crate) fn opened_at(&self) -> i64 {
        match self {
            AnySession::Claude(s) => s.opened_at(),
            AnySession::Codex(_) | AnySession::Acp(_) => i64::MAX,
            #[cfg(test)]
            AnySession::Script(_) => 0,
        }
    }

    pub(crate) async fn next(&mut self) -> Result<DriverEvent, Gone> {
        each!(self, s => s.next().await)
    }

    pub(crate) fn send(&mut self, prompt: &Prompt, setup: &Setup) -> Result<(), NotSent> {
        each!(self, s => s.send(prompt, setup))
    }

    pub(crate) fn answer(&mut self, verdict: Verdict) {
        each!(self, s => s.answer(verdict));
    }

    pub(crate) fn refuse(&mut self, ask: AskId, why: &str) {
        each!(self, s => s.refuse(ask, why));
    }

    pub(crate) fn interrupt(&mut self) -> Stop {
        each!(self, s => s.interrupt())
    }

    pub(crate) fn agents_open(&self) -> bool {
        each!(self, s => s.agents_open())
    }

    pub(crate) fn report_due(&self) -> bool {
        each!(self, s => s.report_due())
    }

    pub(crate) fn has_exited(&mut self) -> bool {
        each!(self, s => s.has_exited())
    }

    pub(crate) fn untold(&self) -> Vec<String> {
        each!(self, s => s.untold())
    }

    pub(crate) fn stop_task(&mut self, task: &str) {
        each!(self, s => s.stop_task(task));
    }

    pub(crate) fn ask(&mut self, question: Question) {
        each!(self, s => s.ask(question));
    }

    pub(crate) async fn end_left(&mut self) -> Vec<BackgroundLine> {
        each!(self, s => s.end_left().await)
    }

    pub(crate) fn leaves(&self) -> bool {
        each!(self, s => s.leaves())
    }

    pub(crate) fn kill(&mut self) {
        each!(self, s => s.kill());
    }

    pub(crate) fn may_run(&self) -> Option<&'static str> {
        each!(self, s => s.may_run())
    }

    pub(crate) async fn close(self) {
        match self {
            AnySession::Claude(s) => s.close().await,
            AnySession::Codex(s) => s.close().await,
            AnySession::Acp(s) => s.close().await,
            #[cfg(test)]
            AnySession::Script(s) => s.close().await,
        }
    }

    pub(crate) async fn ended(&mut self) -> Gone {
        loop {
            if let Err(gone) = self.next().await {
                return gone;
            }
        }
    }

    pub(crate) fn pid(&self) -> Option<u32> {
        each!(self, s => s.pid())
    }

    pub(crate) fn users(&self) -> Option<Users> {
        each!(self, s => s.users())
    }

    pub(crate) fn agent_calls(&self) -> Option<&Arc<Calls>> {
        each!(self, s => s.agent_calls())
    }
}
