//! DRIVERS: how the daemon talks to a coding agent. One conversation with one CLI is a [`Session`];
//! the daemon holds it as [`AnySession`] and knows no CLI beyond that. What a driver has to hold that
//! the compiler does not check, and how to add a CLI: docs/spec/DRIVERS.md §8.

use crate::App;
use crate::control::permissions::Verdict;
use crate::data::store::ModelList;
use crate::features::accounts::Cli;
use crate::features::actions::Action;
use crate::features::agent_tools;
use crate::features::folder::{self, Folder};
use crate::features::projects::NoFolder;
use crate::features::spawned::Calls;
use crate::features::transcripts;
use clerse_protocol::{
    AttachmentInput, Capabilities, Driver, EndReason, NodeId, PermissionMode, RulesGo, UsageWindow,
};
use event::{AskId, BackgroundLine, ContextNow, DriverEvent};
use process::Life;
use remote::Remote;
use std::collections::BTreeSet;
use std::convert::Infallible;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;

pub(crate) mod acp;
pub(crate) mod claude;
pub(crate) mod codex;
pub(crate) mod event;
#[cfg(test)]
mod harm;
mod json;
pub(crate) mod process;
pub(crate) mod remote;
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

pub(crate) fn no_command(driver: Driver, prompt: &str, attached: bool) -> Option<String> {
    match driver {
        Driver::Antigravity => acp::no_command(prompt),
        Driver::Codex => codex::no_command(prompt, attached),
        Driver::Claude | Driver::Unknown => None,
    }
}

pub(crate) fn takes_attachments(driver: Driver, prompt: &str) -> bool {
    driver != Driver::Codex || !codex::is_compact(prompt)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum GoesOn {
    /// In the session itself at its end, else in a copy (ADR 0045).
    AtItsEnd,
    InACopy,
    /// Only the first message after the session's last reply can go on in it (ADR 0035).
    Once,
}

pub(crate) fn goes_on(driver: Driver) -> GoesOn {
    match driver {
        Driver::Claude => GoesOn::AtItsEnd,
        Driver::Codex | Driver::Unknown => GoesOn::InACopy,
        Driver::Antigravity => GoesOn::Once,
    }
}

pub(crate) trait Session {
    async fn next(&mut self) -> Result<DriverEvent, Gone>;
    fn send(&mut self, prompt: &Prompt, setup: &Setup) -> Result<(), NotSent>;
    fn answer(&mut self, verdict: Verdict);
    fn refuse(&mut self, ask: AskId, why: &str);
    fn interrupt(&mut self) -> Stop;
    fn agents_open(&self) -> bool {
        false
    }
    fn report_due(&self) -> bool {
        false
    }
    fn owes_turn(&self) -> bool {
        false
    }
    fn has_exited(&mut self) -> bool {
        false
    }
    fn untold(&self) -> Vec<String> {
        vec![]
    }
    fn stop_task(&mut self, task: &str);
    fn ask(&mut self, _question: Question) {}
    async fn end_left(&mut self) -> Vec<BackgroundLine> {
        Vec::new()
    }
    fn leaves(&self) -> bool {
        false
    }
    fn kill(&mut self);
    fn may_run(&self) -> Option<&'static str> {
        None
    }
    async fn close(self)
    where
        Self: Sized,
    {
    }
    fn fits(was: &Setup, wanted: &Setup) -> bool;
    fn pid(&self) -> Option<u32>;
    fn users(&self) -> Option<Users> {
        None
    }
    fn life(&self) -> Option<&Arc<Life>> {
        None
    }
    fn agent_calls(&self) -> Option<&Arc<Calls>> {
        None
    }
    fn remote(&self) -> Option<&Remote> {
        None
    }
}

#[derive(Clone, Default)]
pub(crate) struct Users(Arc<()>);

impl Users {
    pub(crate) fn sessions(&self, own: usize) -> usize {
        Arc::strong_count(&self.0).saturating_sub(1 + own)
    }
}

pub(crate) enum Question {
    Usage(oneshot::Sender<Vec<UsageWindow>>),
    Context(oneshot::Sender<ContextNow>),
    Models(oneshot::Sender<ModelList>),
}

pub(crate) enum Stop {
    Asked(Duration),
    MustKill,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Folders {
    pub works_in: Folder,
    pub others: Vec<Folder>,
    pub clerse: Option<Folder>,
    pub rules_go: RulesGo,
    pub is_blank_project: bool,
    pub our_links: BTreeSet<String>,
}

impl Folders {
    pub(crate) fn unread(works_in: &Path) -> Self {
        Self::just(Folder::unread(works_in))
    }

    pub(crate) fn just(folder: Folder) -> Self {
        Self {
            works_in: folder,
            others: vec![],
            clerse: None,
            rules_go: RulesGo::default(),
            is_blank_project: false,
            our_links: BTreeSet::new(),
        }
    }

    pub(crate) fn works_in_clerse(&self) -> bool {
        (self.clerse.as_ref()).is_some_and(|clerse| clerse.named() == self.works_in.named())
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = &Folder> {
        [&self.works_in].into_iter().chain(self.added())
    }

    pub(crate) fn added(&self) -> impl Iterator<Item = &Folder> {
        let clerse = self.clerse.iter().filter(|_| !self.works_in_clerse());
        self.others.iter().chain(clerse)
    }

    pub(crate) fn also_in(&self, driver: Driver) -> Result<Vec<String>, Gone> {
        let mut all = vec![];
        for folder in self.added().map(Folder::real) {
            folder_is_there(folder, driver)?;
            let path = folder.display().to_string();
            if folder != self.works_in.real() && !all.contains(&path) {
                all.push(path);
            }
        }
        Ok(all)
    }

    pub(crate) fn where_rules_go(&self) -> Option<String> {
        if self.works_in_clerse() || !matches!(self.rules_go, RulesGo::Clerse | RulesGo::Linked) {
            return None;
        }
        let home = self.clerse.as_ref()?.named().to_str()?;
        let rules = Path::new(home).join("CLAUDE.md");
        Some(format!(
            "This project's own files (CLAUDE.md, .claude, notes, rules) live in {home}, never in \
             the repository: write lasting rules to {}.",
            rules.display()
        ))
    }

    pub(crate) fn memory(&self) -> Option<String> {
        let clerse = self.clerse.as_ref().filter(|_| self.is_blank_project)?;
        Some(clerse.named().join("memory").to_str()?.to_owned())
    }

    pub(crate) fn repos(&self) -> Vec<String> {
        let all = [&self.works_in].into_iter().chain(&self.others);
        let repos = all.filter(|_| !self.works_in_clerse());
        repos
            .map(|repo| repo.named().display().to_string())
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Setup {
    pub cli: Cli,
    pub folders: Folders,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub purpose: Purpose,
    pub chat_key: String,
    pub agent_tools: Option<Vec<Action>>,
    pub figures: bool,
    pub own_settings: bool,
}

impl Setup {
    pub(crate) fn cwd(&self) -> &Path {
        self.folders.works_in.named()
    }
}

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
    /// The session itself. It ends with the reply `after`; `at`: where a copy is cut (ADR 0045).
    /// `total_anew`: after a stopped or cut-off reply the CLI's total began at 0 (DRIVERS §4.5).
    Continue {
        session_id: String,
        at: Option<String>,
        after: NodeId,
        total_anew: bool,
    },
    /// A copy, up to `at` if that is known. `moves`: it goes on in another folder (ADR 0047).
    Fork {
        session_id: String,
        at: Option<String>,
        moves: bool,
    },
}

impl Origin {
    pub(crate) fn from(session_id: Option<String>, at: Option<String>) -> Self {
        match session_id {
            Some(session_id) => Origin::Fork {
                session_id,
                at,
                moves: false,
            },
            None => Origin::New,
        }
    }

    pub(crate) fn copied(self) -> Option<Self> {
        match self {
            Origin::Continue { session_id, at, .. } => {
                at.map(|at| Origin::from(Some(session_id), Some(at)))
            }
            Origin::New | Origin::Fork { .. } => Some(self),
        }
    }

    pub(crate) fn costs_from_zero(&self) -> bool {
        matches!(
            self,
            Origin::New
                | Origin::Continue {
                    total_anew: true,
                    ..
                }
        )
    }

    pub(crate) fn session(&self) -> Option<&str> {
        match self {
            Origin::New => None,
            Origin::Continue { session_id, .. } | Origin::Fork { session_id, .. } => {
                Some(session_id)
            }
        }
    }

    pub(crate) fn at(&self) -> Option<&str> {
        match self {
            Origin::New => None,
            Origin::Continue { at, .. } | Origin::Fork { at, .. } => at.as_deref(),
        }
    }
}

/// Claude reads the file of each `@path` in the last text block and asks nobody (DRIVERS.md 4.5).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PromptText {
    foreign: String,
    users_or_clerses: Option<String>,
}

impl PromptText {
    pub(crate) fn own(text: impl Into<String>) -> Self {
        PromptText {
            foreign: String::new(),
            users_or_clerses: Some(text.into()),
        }
    }

    pub(crate) fn foreign(text: impl Into<String>) -> Self {
        PromptText {
            foreign: text.into(),
            users_or_clerses: None,
        }
    }

    pub(crate) fn behind(self, foreign: String, clerses_line: &str) -> Self {
        match self.users_or_clerses {
            Some(own) if self.foreign.is_empty() => PromptText {
                foreign,
                users_or_clerses: Some(format!("{clerses_line}{own}")),
            },
            own => PromptText {
                foreign: format!("{foreign}{clerses_line}{}", self.foreign),
                users_or_clerses: own,
            },
        }
    }

    pub(crate) fn whole(&self) -> String {
        let own = self.users_or_clerses.as_deref().unwrap_or("");
        format!("{}{own}", self.foreign)
    }
}

pub(crate) struct Prompt {
    pub text: PromptText,
    pub attachments: Vec<AttachmentInput>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Gone {
    pub reason: EndReason,
    pub message: String,
    pub log: Option<String>,
}

impl Gone {
    pub(crate) fn for_log(&self) -> String {
        let message = match self.reason {
            EndReason::SpawnFailed | EndReason::Internal | EndReason::NotSaved => {
                Some(&self.message)
            }
            _ => None,
        };
        let log = self.log.as_ref().or(message);
        failure_for_log(self.reason, None, log.map(String::as_str))
    }
}

pub(crate) fn failure_for_log(
    reason: EndReason,
    api_status: Option<u16>,
    log: Option<&str>,
) -> String {
    let status = api_status.map_or_default(|s| format!(" (api_status {s})"));
    let log = log.map_or_default(|log| format!(": {log}"));
    format!("{reason:?}{status}{log}")
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum NotOpen {
    Failed(Gone),
    SessionGone(String),
}

impl NotOpen {
    pub(crate) fn into_gone(self) -> Gone {
        match self {
            NotOpen::Failed(gone) => gone,
            NotOpen::SessionGone(message) => Gone {
                reason: EndReason::CliError,
                message,
                log: Some("its session is gone".into()),
            },
        }
    }
}

impl From<Gone> for NotOpen {
    fn from(gone: Gone) -> Self {
        NotOpen::Failed(gone)
    }
}

pub(crate) fn fits(was: &Setup, wanted: &Setup) -> bool {
    if was.folders != wanted.folders {
        return false;
    }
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
    Script(Box<script::ScriptSession>),
}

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

pub(crate) async fn ask_all<T>(
    app: &Arc<App>,
    setup: &Setup,
    origin: &Origin,
    questions: impl IntoIterator<Item = Question>,
    answers: impl Future<Output = T>,
) -> Option<T> {
    let mut session = (AnySession::open(app, setup, origin, None).await)
        .map_err(NotOpen::into_gone)
        .inspect_err(|gone| {
            let (driver, why) = (setup.cli.driver, gone.for_log());
            eprintln!("clerse-daemon: nobody to ask: {driver:?}: {why}");
        })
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

fn folder_is_there(folder: &Path, driver: Driver) -> Result<(), Gone> {
    let speaks_json = matches!(driver, Driver::Codex | Driver::Antigravity);
    let message = match folder.metadata() {
        Ok(there) if there.is_dir() && speaks_json && folder.to_str().is_none() => format!(
            "The name of the folder {} is not UTF-8, and {driver:?} is told its folder in JSON, \
             which has no place for that. Rename the folder, then send again.",
            folder.display()
        ),
        Ok(there) if there.is_dir() => return Ok(()),
        Ok(_) => NoFolder::IsAFile.stops_a_message(folder),
        Err(e) => NoFolder::Unread(e).stops_a_message(folder),
    };
    Err(Gone {
        reason: EndReason::SpawnFailed,
        message,
        log: None,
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
    pub(crate) async fn open(
        app: &Arc<App>,
        setup: &Setup,
        origin: &Origin,
        name: Option<&str>,
    ) -> Result<AnySession, NotOpen> {
        folder_is_there(setup.cwd(), setup.cli.driver)?;
        let is_used = || {
            folder::still_used(app, &setup.folders, setup.cli.driver)
                && setup.folders.again(app) == setup.folders
        };
        match setup.cli.driver {
            Driver::Claude => {
                let tools = agent_tools::give(app, setup);
                let mut now = setup.clone();
                let held = (now.own_settings).then(|| folder::settings_held(app, &now));
                if now.own_settings && !is_used() {
                    if matches!(now.purpose, Purpose::Chat { .. }) {
                        return Err(NotOpen::Failed(Gone {
                            reason: EndReason::CliError,
                            message: claude::CHANGED_AT_START.into(),
                            log: Some(
                                "the folder's Claude settings changed before this start".into(),
                            ),
                        }));
                    }
                    eprintln!(
                        "clerse-daemon: warn: {}: its Claude settings changed before this start: left out",
                        now.cwd().display()
                    );
                    now.own_settings = false;
                }
                let held = held.filter(|_| now.own_settings);
                let held = held.map(|held| Box::new(held) as claude::Held);
                let login = now.cli.config_dir.as_deref();
                let projects = transcripts::projects_dir(&app.transcripts_dir, login);
                claude::ClaudeSession::open(&now, origin, name, tools, held, projects)
                    .map(|s| AnySession::Claude(Box::new(s)))
                    .map_err(NotOpen::Failed)
            }
            Driver::Codex => (codex::CodexSession::open(app, setup, origin).await)
                .map(|s| AnySession::Codex(Box::new(s))),
            Driver::Antigravity if !is_used() => Err(NotOpen::Failed(Gone {
                reason: EndReason::CliError,
                message:
                    "What Antigravity reads from this folder changed while it was starting, so \
                          nothing was sent. Send again: you are asked about it first."
                        .into(),
                log: Some("the folder's files for Antigravity changed before this start".into()),
            })),
            Driver::Antigravity => (acp::AcpSession::open(app, setup, origin).await)
                .map(|s| AnySession::Acp(Box::new(s))),
            Driver::Unknown => Err(NotOpen::Failed(Gone {
                reason: EndReason::SpawnFailed,
                message: "this account's CLI cannot run a turn yet".into(),
                log: None,
            })),
        }
    }

    pub(crate) fn files_since(&self) -> Option<i64> {
        match self {
            AnySession::Claude(s) => Some(s.opened_at()),
            AnySession::Codex(_) | AnySession::Acp(_) => None,
            #[cfg(test)]
            AnySession::Script(_) => Some(0),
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

    pub(crate) fn owes_turn(&self) -> bool {
        each!(self, s => s.owes_turn())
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

    pub(crate) fn life(&self) -> Option<&Arc<Life>> {
        each!(self, s => s.life())
    }

    pub(crate) fn agent_calls(&self) -> Option<&Arc<Calls>> {
        each!(self, s => s.agent_calls())
    }

    pub(crate) fn remote(&self) -> Option<&Remote> {
        each!(self, s => s.remote())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn a_folder_whose_name_is_not_utf8_is_refused_where_it_would_be_sent_as_json() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9"));
        std::fs::create_dir(&folder).unwrap();
        for driver in [Driver::Codex, Driver::Antigravity] {
            let gone = folder_is_there(&folder, driver).unwrap_err();
            assert_eq!(gone.reason, EndReason::SpawnFailed);
            assert!(gone.message.contains("not UTF-8"), "{}", gone.message);
        }
        assert_eq!(folder_is_there(&folder, Driver::Claude), Ok(()));
        let named = root.path().join("café");
        std::fs::create_dir(&named).unwrap();
        assert_eq!(folder_is_there(&named, Driver::Codex), Ok(()));
    }
}
