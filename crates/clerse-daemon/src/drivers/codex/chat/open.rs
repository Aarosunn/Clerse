//! Opening a conversation: its process, its thread and the rights it gets, or why there is none.

use super::super::command::{Launch, path_text};
use super::super::connection::{Connection, Error, Limits};
use super::super::images::Images;
use super::super::keep_limits;
use super::super::session::Session as Thread;
use super::super::wire::{Open, ThreadOptions};
use super::{CodexSession, Done, Phase, access};
use crate::App;
use crate::drivers::event::End;
use crate::drivers::{Gone, Origin, Purpose, Setup};
use crate::features::accounts::Cli;
use crate::features::agent_tools;
use crate::features::agent_tools::Given;
use clerse_protocol::EndReason;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use tokio::task::JoinSet;
use tokio::time::Instant;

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
        if let Some(limits) = connection.limits() {
            app.spawn(keep_limits(app.clone(), cli.clone(), limits));
        }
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
    pub(super) async fn open_in(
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

    pub(super) fn new(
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
            begun: false,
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
            may_run: false,
            work: JoinSet::new(),
            user: connection.users.clone(),
            connection,
            agent_tools: None,
            our_calls: Vec::new(),
        }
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
