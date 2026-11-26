//! Clerse daemon: owns the conversation DAG in SQLite, drives `claude -p` one turn at a time,
//! bridges permission prompts, and serves the `clerse_protocol` API on a Unix socket.
//!
//! Module map: `store` (SQLite) · `claude` (CLI process + line parser + turn runner) ·
//! `permissions` (pending approvals) · `ipc` (socket server, request dispatch).

mod claude;
mod ipc;
mod permissions;
mod store;

use clerse_protocol::{Event, ProjectId};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use tokio::task::JoinSet;

pub struct Config {
    pub socket: PathBuf,
    pub db_path: PathBuf,
    /// Used unless the `global/claude_bin` setting overrides it.
    pub claude_bin: PathBuf,
}

/// State shared by every connection and turn.
pub(crate) struct App {
    pub store: store::Store,
    pub perms: permissions::Permissions,
    /// Every emitted event, tagged with its project; each connection filters by subscription.
    pub events: broadcast::Sender<(ProjectId, Event)>,
    /// v0 runs one turn at a time across all projects (ADR 0001 #5).
    pub busy: AtomicBool,
    pub claude_bin: PathBuf,
    /// Connections, turns and timers, so shutdown can stop them all (and kill `claude`).
    tasks: Mutex<JoinSet<()>>,
}

impl App {
    /// Persist the event, then fan it out to subscribers.
    pub fn emit(&self, project_id: ProjectId, event: Event) {
        // ponytail: every assistant_delta becomes a row (one per few tokens). Fine for a personal
        // log; if the table gets big, persist only turn-level events and drop deltas after Done.
        let v = serde_json::to_value(&event).expect("events serialize");
        let kind = v["event"].as_str().unwrap_or("unknown");
        if let Err(e) = self
            .store
            .insert_event(v["node_id"].as_i64(), kind, &v.to_string())
        {
            eprintln!("clerse-daemon: could not persist {kind} event: {e}");
        }
        // Err only means nobody is subscribed right now; the event is still in the DB.
        let _ = self.events.send((project_id, event));
    }

    pub fn spawn(&self, fut: impl Future<Output = ()> + Send + 'static) {
        let mut tasks = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        // Reap finished tasks so a long-lived daemon doesn't accumulate them.
        while tasks.try_join_next().is_some() {}
        tasks.spawn(fut);
    }
}

/// A running daemon. Dropping it does not stop it; call [`Handle::shutdown`].
pub struct Handle {
    app: Arc<App>,
    accept: tokio::task::JoinHandle<()>,
    socket: PathBuf,
}

impl Handle {
    /// Stop accepting, drop every connection and turn (killing any `claude` child), remove the socket.
    pub async fn shutdown(self) {
        self.accept.abort();
        let _ = self.accept.await;
        let mut tasks =
            std::mem::take(&mut *self.app.tasks.lock().unwrap_or_else(|e| e.into_inner()));
        tasks.shutdown().await;
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// Open the DB, recover from a crash, bind the socket, and start serving in the background.
pub async fn start(config: Config) -> io::Result<Handle> {
    if let Some(dir) = config.db_path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let store = store::Store::open(&config.db_path).map_err(io::Error::other)?;
    let failed = store.fail_streaming_nodes().map_err(io::Error::other)?;
    if failed > 0 {
        eprintln!("clerse-daemon: marked {failed} interrupted turn(s) as error");
    }
    let listener = ipc::bind(&config.socket).await?;
    let app = Arc::new(App {
        store,
        perms: permissions::Permissions::default(),
        events: broadcast::channel(4096).0,
        busy: AtomicBool::new(false),
        claude_bin: config.claude_bin,
        tasks: Mutex::new(JoinSet::new()),
    });
    let accept = tokio::spawn(ipc::accept_loop(app.clone(), listener));
    Ok(Handle {
        app,
        accept,
        socket: config.socket,
    })
}

/// Run until SIGINT/SIGTERM.
pub async fn run(config: Config) -> io::Result<()> {
    let socket = config.socket.clone();
    let handle = start(config).await?;
    eprintln!("clerse-daemon: listening on {}", socket.display());
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
    eprintln!("clerse-daemon: shutting down");
    handle.shutdown().await;
    Ok(())
}
