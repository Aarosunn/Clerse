use super::super::command::{Launch, path_text};
use super::super::connection::{Connection, Error, Limits};
use super::super::images::Images;
use super::super::keep_limits;
use super::super::session::Session as Thread;
use super::super::wire::{Access, Open, ThreadOptions};
use super::{CodexSession, Done, Phase, access};
use crate::App;
use crate::drivers::{Folders, Gone, NotOpen, Origin, Purpose, Setup, folder_is_there};
use crate::features::accounts::Cli;
use crate::features::agent_tools;
use crate::features::agent_tools::Given;
use crate::features::folder::Folder;
use clerse_protocol::{Driver, EndReason};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use tokio::task::JoinSet;
use tokio::time::Instant;

impl CodexSession {
    pub(crate) async fn open(
        app: &Arc<App>,
        setup: &Setup,
        origin: &Origin,
    ) -> Result<Self, NotOpen> {
        let cli = &setup.cli;
        let mut launch = Launch::new(&cli.bin, &app.data_dir);
        launch.home = cli.config_dir.clone();
        let ephemeral = !matches!(setup.purpose, Purpose::Chat { .. });
        let open = match origin.session() {
            None => Open::New { ephemeral },
            Some(session_id) => Open::Fork {
                thread_id: session_id.to_owned(),
                last_turn_id: origin.at().map(str::to_owned),
                ephemeral,
                moves: matches!(origin, Origin::Fork { moves: true, .. }),
            },
        };
        let agent_tools = (!ephemeral)
            .then(|| agent_tools::give(app, setup))
            .flatten();
        let access = access(&setup.purpose);
        let options = ThreadOptions {
            cwd: setup.folders.works_in.real().into(),
            also_in: match access {
                Access::Auto => also_in(&setup.folders)?,
                Access::Bypass | Access::Aside => vec![],
            },
            model: setup.model.clone(),
            effort: setup.effort.clone(),
            access,
            config: agent_tools.as_ref().map_or_default(tools_config),
        };
        let connection = (app.codex.get(&launch, Limits::default()).await)
            .map_err(|e| not_open(app, cli, &e))?;
        if let Some(limits) = connection.limits() {
            app.spawn(keep_limits(app.clone(), cli.clone(), limits));
        }
        let mut session = Self::open_in(app, setup, origin, connection, &open, &options).await?;
        session.agent_tools = agent_tools;
        let (app, connection) = (app.clone(), session.connection.clone());
        session.work.spawn(async move {
            app.codex.learn_models(&launch, &connection).await;
            Done::Asked
        });
        Ok(session)
    }

    pub(super) async fn open_in(
        app: &Arc<App>,
        setup: &Setup,
        origin: &Origin,
        connection: Arc<Connection>,
        open: &Open,
        options: &ThreadOptions,
    ) -> Result<Self, NotOpen> {
        let cli = &setup.cli;
        let failed = |e: Error| NotOpen::Failed(not_open(app, cli, &e));
        let _user = connection.users.clone();
        if origin.session().is_some() && origin.at().is_none() {
            let why = "it is not known where in the Codex conversation this chat goes on";
            return Err(NotOpen::SessionGone(why.into()));
        }
        let (opened, mut thread) = match Thread::open(&connection, open, options).await {
            Ok(open) => open,
            Err(e) if refused_fork(&e) => {
                return Err(NotOpen::SessionGone(app.codex.explain(&cli.bin, &e)));
            }
            Err(e) => return Err(failed(e)),
        };
        let copied = origin.session().zip(origin.at());
        thread.knows_rules = copied.and_then(|(from, turn)| app.codex.rules_known(from, turn));
        Ok(Self::new(app, setup, connection, thread, opened.model))
    }

    pub(super) fn new(
        app: &Arc<App>,
        setup: &Setup,
        connection: Arc<Connection>,
        thread: Thread,
        model: Option<String>,
    ) -> Self {
        Self {
            app: app.clone(),
            cli: setup.cli.clone(),
            thread_id: thread.thread_id().to_owned(),
            folder: path_text(setup.folders.works_in.real()),
            thread: Some(thread),
            model,
            phase: Phase::Idle,
            wait_for_turn_id: Vec::new(),
            sent: 0,
            begun: false,
            told_figures: None,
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

/// Codex ends a call after `tool_timeout_sec`, so that is more than the longest wait (ADR 0031).
fn tools_config(given: &Given) -> Map<String, Value> {
    let mut server = given.server();
    server["tool_timeout_sec"] = (agent_tools::MAX_WAIT_SECS + 20).into();
    let servers = json!({ agent_tools::SERVER: server });
    Map::from_iter([("mcp_servers".to_owned(), servers)])
}

pub(super) fn also_in(folders: &Folders) -> Result<Vec<String>, Gone> {
    let mut all = vec![];
    for folder in folders.added().map(Folder::real) {
        folder_is_there(folder, Driver::Codex)?;
        let path = path_text(folder);
        if folder != folders.works_in.real() && !all.contains(&path) {
            all.push(path);
        }
    }
    Ok(all)
}

fn refused_fork(e: &Error) -> bool {
    matches!(e, Error::Refused { method, .. } if *method == "thread/fork")
}

pub(super) fn not_open(app: &App, cli: &Cli, e: &Error) -> Gone {
    let reason = match e {
        Error::Spawn(_) => EndReason::SpawnFailed,
        Error::Closed(_) => EndReason::Crashed,
        _ => EndReason::CliError,
    };
    Gone {
        reason,
        message: app.codex.explain(&cli.bin, e),
        log: Some(e.for_log("Codex")),
    }
}
