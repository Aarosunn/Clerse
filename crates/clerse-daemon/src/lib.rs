//! Clerse daemon: owns the conversation DAG in SQLite, drives `claude -p` (one turn per window, ADR 0008),
//! bridges permission prompts, and serves the `clerse_protocol` API on a Unix socket.
//!
//! Module map: `data` (SQLite store) · `control` (permission bridge) · `execution` (starting and running a turn, pool of
//! persistent processes) · `communication` (socket server, request dispatch) · `drivers` (`claude`, `codex`: command,
//! process, lines in and out) · `features` (btw side questions, chat, plan, context snapshots,
//! background shells, Views) · `errors` (a request's refusals) ·
//! `lock` (one daemon per socket and per database) · `log` (its messages).

/// The standard `eprintln!`, but for one thing: it panics when it cannot write, and this one goes on.
/// The daemon's messages go to a file on the disk its data is on (`daemon.log`), so on a full disk
/// the line that says a save failed would end the turn's task before it says so to the user.
///
/// Defined before the modules, it is the `eprintln!` of all of them, those of the crate's binaries
/// that import it included.
#[macro_export]
macro_rules! eprintln {
    ($($line:tt)*) => {
        $crate::log::line(::std::format_args!($($line)*))
    };
}

mod communication;
mod control;
mod data;
mod drivers;
mod errors;
mod execution;
mod features;
mod in_time;
mod lock;
#[doc(hidden)]
pub mod log;
pub mod memory;
mod program;

use clerse_protocol::{
    AgentStatus, ErrorCode, Event, NodeId, NodeStatus, ProjectId, RpcError, Work,
};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{Notify, broadcast};
use tokio::task::JoinSet;

/// Removes from `cmd` the environment `claude` must never inherit (CLAUDE.md hard rule: the
/// variables that carry or pick a login, and `CLERSE_*`, which would lead the agent to our
/// socket). Every spawn of the daemon gets it. Not `CLAUDE_CONFIG_DIR`: the daemon sets or removes
/// that per account. Public for the real tier's recorder (`tests/real/record.rs`), which spawns
/// `claude` itself for flags the daemon cannot pass yet and keeps the login it was started with.
pub fn scrub_claude_env(cmd: &mut tokio::process::Command) {
    drivers::process::scrub_inherited_env(cmd);
}

/// `clerse-daemon agent-tools`, instead of a daemon.
pub use communication::agent_socket::{RELAY_ARG, relay as relay_agent_tools};
pub use drivers::process::guard::{GUARD_ARG, guard_with, run as guard};

/// The `codex` on this computer, for [`Config::codex_bin`].
pub fn find_codex() -> Option<PathBuf> {
    drivers::codex::command::found()
}

/// The `agy` on this computer, for [`Config::agy_bin`]. Only looked for, never started.
pub fn find_agy() -> Option<PathBuf> {
    drivers::acp::command::found()
}
pub use features::transcripts::{TRANSCRIPTS_DIR_ENV, transcripts_dir};

pub struct Config {
    pub socket: PathBuf,
    pub db_path: PathBuf,
    /// Used unless the `global/claude_bin` setting overrides it.
    pub claude_bin: PathBuf,
    /// The `codex` of accounts that name none. If there is one and no account is Codex's, one is
    /// added. `None`: none was found; it is looked for again when an account needs it.
    pub codex_bin: Option<PathBuf>,
    /// The `agy` (Antigravity) of accounts that name none. If there is one and no account is
    /// Antigravity's, one is added. `None`: there is none, and it is not looked for again.
    pub agy_bin: Option<PathBuf>,
    /// Root directory of Claude Code CLI session transcripts (`$CLERSE_TRANSCRIPTS_DIR`, else
    /// `<home>/.claude/projects`). Used by the 7-day `/clear` retention sweep (ADR 0015).
    pub transcripts_dir: PathBuf,
    /// This program: a CLI starts it with [`RELAY_ARG`] ([`relay_agent_tools`]) to let its chat
    /// start agents (ADR 0031). `None`: chats cannot.
    pub agent_tools: Option<PathBuf>,
}

/// The tag of an event about no one workspace ([`App::emit_to_all`]): every connection gets it.
/// Workspace ids start at 1.
pub(crate) const NO_PROJECT: ProjectId = 0;

/// How many events a client may be behind before it misses one and is disconnected. A power of two:
/// the channel rounds up to one.
pub(crate) const EVENTS_KEPT: usize = if cfg!(test) { 64 } else { 4096 };

/// State shared by every connection and turn.
pub(crate) struct App {
    pub store: data::store::Store,
    /// The lock beside the database ([`lock::claim_data`]). After `store`: fields are dropped in
    /// order, so the database is closed when another daemon gets it. `None` in tests.
    _data_lock: Option<std::fs::File>,
    pub perms: control::permissions::Permissions,
    /// Every emitted event, tagged with its project (or [`NO_PROJECT`]); each connection filters
    /// by subscription. Shared, not copied, into each: the channel's slots are all allocated up
    /// front, so they hold a pointer and not an [`Event`].
    pub events: broadcast::Sender<(ProjectId, Arc<Event>)>,
    /// See [`App::workspace_changes`].
    workspace_changes: Mutex<()>,
    /// See [`App::view_changes`].
    view_changes: Mutex<()>,
    /// See [`App::account_changes`].
    account_changes: Mutex<()>,
    /// See [`App::commands_changes`].
    commands_changes: Mutex<()>,
    /// See [`App::mode_changes`].
    mode_changes: Mutex<()>,
    /// See [`App::clear_changes`].
    clear_changes: Mutex<()>,
    /// How often each workspace's canvas was stored since the start: what a connection has seen of it
    /// says whether another one stored it since. Held while a canvas is read or stored.
    pub(crate) canvases_stored: Mutex<std::collections::HashMap<ProjectId, u64>>,
    /// Held by `turn.restore`, `node.delete` and `node.restore`, which undo each other, also while
    /// one waits for a turn to stop: they are done in the order they were asked for, so the last one
    /// holds. Taken before `clear_changes`.
    pub(crate) undo_order: tokio::sync::Mutex<()>,
    /// The last `project_activity` value sent per workspace (absent: none sent, reads as
    /// `None`). Held while one is worked out and sent, so a workspace's go out in order.
    activity: Mutex<std::collections::HashMap<ProjectId, Option<i64>>>,
    /// Running turns (ADR 0008): at most one per window (a chat, or a branch of it), at most
    /// `max_turns` in all; and beside them the agents chats started (ADR 0031), at most
    /// `max_agents`.
    turns: Mutex<Vec<ActiveTurn>>,
    /// Rings each time a turn slot is free again, for [`App::stop_turns`].
    turn_ended: Notify,
    /// Running side questions (ADR 0007): wakes one to kill it. Independent of `turns`.
    pub(crate) asides: Mutex<std::collections::HashMap<clerse_protocol::AsideId, Arc<Notify>>>,
    /// Chats currently running a one-shot `chat.describe` aside (ADR 0014).
    pub(crate) describing: Mutex<std::collections::HashSet<NodeId>>,
    /// `daemon.stop`: wakes [`run`].
    pub(crate) stop: Notify,
    /// Rings after an answer or an event: [`memory::give_back`] has something to look at.
    pub(crate) worked: Notify,
    /// A stop was accepted: nothing new starts.
    stopping: AtomicBool,
    /// Idle persistent `claude` processes (P1, ADR 0009); running turns hold theirs themselves.
    pub(crate) live: execution::pool::Pool,
    /// The commands running in the background, in idle processes and in those with a turn.
    pub(crate) shells: features::shells::Shells,
    /// How many agents run, in the same processes. Counted there and not in the store: what could
    /// not be written must neither end an agent nor keep one.
    pub(crate) agents_running: Arc<AtomicU32>,
    /// The settings files of folders already read (ADR 0032).
    pub(crate) folder_files: features::folder::Known,
    /// The folders that somebody looks into now, beside `folder_files`: where an edit leads, what a new
    /// workspace is.
    pub(crate) looking: in_time::Late,
    /// Rings at each answer about a folder: agents wait for it.
    pub(crate) folder_answered: Notify,
    /// Who was asked for its limits, and when.
    pub(crate) limits_asked: features::usage::Asked,
    /// The logins that are being asked for their models.
    pub(crate) models_asked: features::models::Asked,
    /// The replies whose context is being asked for again.
    pub(crate) contexts_asked: Mutex<std::collections::HashSet<NodeId>>,
    /// How a CLI reaches the agent tools; `None`: no chat has them.
    pub(crate) agent_server: Option<communication::agent_socket::Server>,
    /// The keys of the CLI sessions that have the agent tools.
    pub(crate) agent_keys: Arc<communication::agent_socket::Keys>,
    pub claude_bin: PathBuf,
    /// See [`Config::codex_bin`].
    pub codex_bin: Option<PathBuf>,
    /// See [`Config::agy_bin`].
    pub agy_bin: Option<PathBuf>,
    /// The running Codex processes, one per login.
    pub(crate) codex: drivers::codex::shared::Connections,
    /// The running Antigravity processes, one per login.
    pub(crate) agy: drivers::acp::shared::Connections,
    /// Root directory for the `/clear` replaced-transcript retention sweep (ADR 0015).
    pub transcripts_dir: PathBuf,
    /// The daemon's own folder: the database's.
    pub data_dir: PathBuf,
    /// `DaemonVersion::started_at`.
    pub(crate) started_at: i64,
    /// The file it was started from, if the system says.
    pub(crate) program: Option<program::Program>,
    /// Connections, turns and timers, so shutdown can stop them all (and kill `claude`).
    tasks: Mutex<JoinSet<()>>,
}

/// State tracked per running turn in [`App::turns`].
struct ActiveTurn {
    /// Head of the window it runs in (`None` briefly in `begin_turn` while a brand-new window is
    /// inserting its user node, before `NodeCreated` is emitted: it counts against the cap).
    window_head: Option<NodeId>,
    /// The reply it writes, once that is stored.
    reply: Option<NodeId>,
    /// Wakes the turn's reader on `turn.cancel`. The slot's identity too.
    cancel: Arc<Notify>,
    /// An agent's turn: the reply that started it.
    parent: Option<NodeId>,
    /// The reply it writes, if that one can start agents.
    starts: Option<NodeId>,
    /// It was stopped, or its reply is over: it starts no agent any more. Set with this list locked, as
    /// an agent's place is taken, so none starts behind a Stop.
    closed: bool,
}

/// How long `turn.restore` and `node.delete` wait for the turn they stop. A kill takes a moment;
/// this also leaves room for a CLI that is first asked to end the turn by itself.
pub(crate) const STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// A running turn's place among [`App::turns`], from [`App::claim_turn`]: free again when dropped
/// (turn finished, failed, or aborted).
pub(crate) struct TurnSlot {
    app: Arc<App>,
    pub(crate) cancel: Arc<Notify>,
}

impl TurnSlot {
    /// The turn's nodes are stored: it runs in the window its `reply` is in. That is also asked for one
    /// that goes on in a window: a `node.restore` since the claim can have parted it from that. Under
    /// [`App::clear_changes`], like the storing.
    pub(crate) fn writes(&self, reply: NodeId) {
        let head = self.app.window_of(reply);
        let mut turns = self.app.turns();
        if let Some(t) = turns.iter_mut().find(|t| self.is(t)) {
            t.reply = Some(reply);
            t.window_head = head.or(t.window_head);
        }
    }

    /// The head of the window the turn runs in.
    pub(crate) fn window(&self) -> Option<NodeId> {
        self.app.turns().iter().find(|t| self.is(t))?.window_head
    }

    /// The turn writes `reply`, and that one can start agents.
    pub(crate) fn starts_agents(&self, reply: NodeId) {
        let mut turns = self.app.turns();
        if let Some(t) = turns.iter_mut().find(|t| self.is(t)) {
            t.starts = Some(reply);
        }
    }

    fn is(&self, t: &ActiveTurn) -> bool {
        Arc::ptr_eq(&t.cancel, &self.cancel)
    }
}

impl Drop for TurnSlot {
    fn drop(&mut self) {
        self.app.turns().retain(|t| !self.is(t));
        self.app.turn_ended.notify_waiters();
        features::shells::turn_over(&self.app);
    }
}

impl App {
    /// Log the event ([`App::log_event`]), then fan it out to subscribers.
    pub fn emit(&self, project_id: ProjectId, event: Event) {
        // Text deltas are not logged (ADR 0021): the node or aside row holds the whole text, and
        // a row per token was one SQLite write per token.
        if !matches!(
            event,
            Event::AssistantDelta { .. }
                | Event::ThinkingDelta { .. }
                | Event::ToolOutput { .. }
                | Event::AsideDelta { .. }
        ) {
            self.log_event(&event);
            self.worked.notify_one();
        }
        // A node's change may start or end the workspace's running state: every Hub hears of it.
        let node_change = matches!(
            event,
            Event::NodeCreated { .. } | Event::NodeUpdated { .. } | Event::NodeDeleted { .. }
        );
        // Err only means nobody is subscribed right now; the event is still in the DB.
        let goes_on = match &event {
            Event::NodeUpdated { node } if node.status == NodeStatus::Streaming => {
                Some(node.created_at)
            }
            _ => None,
        };
        let _ = self.events.send((project_id, Arc::new(event)));
        if node_change && project_id != NO_PROJECT {
            self.note_activity(project_id, goes_on);
        }
    }

    /// Append `event` to the `events` table. A failure is reported, never fatal.
    fn log_event(&self, event: &Event) {
        let mut v = serde_json::to_value(event).expect("events serialize");
        // The inbox reads its answered requests back from here.
        if !matches!(event, Event::ControlRequest(_)) {
            for (within, field) in STORED_ELSEWHERE {
                // `pointer_mut`, not an index: that would insert the missing keys into every other event.
                if let Some(o) = v.pointer_mut(within).and_then(|o| o.as_object_mut()) {
                    o.remove(field);
                }
            }
        }
        let kind = v["event"].as_str().unwrap_or("unknown");
        if let Err(e) = self
            .store
            .insert_event(v["node_id"].as_i64(), kind, &v.to_string())
        {
            eprintln!("clerse-daemon: could not persist {kind} event: {e}");
        }
    }

    /// Send `project_activity` for `project_id` if its running state differs from the last one
    /// sent (none sent reads as `None`: a daemon starts with nothing streaming).
    /// `goes_on`: the change is only a new version of a reply made then, which still runs. Beside one
    /// as old, that says nothing new, and a turn sends many: the store is not asked.
    fn note_activity(&self, project_id: ProjectId, goes_on: Option<i64>) {
        let mut sent = self.activity.lock().unwrap_or_else(|e| e.into_inner());
        let known = sent.get(&project_id).copied().flatten();
        if goes_on.is_some_and(|made| known.is_some_and(|since| since <= made)) {
            return;
        }
        let now = match self.store.running_since(project_id) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("clerse-daemon: could not read project {project_id}'s activity: {e}");
                return;
            }
        };
        if sent.get(&project_id).copied().flatten() != now {
            sent.insert(project_id, now);
            self.emit_to_all(Event::ProjectActivity {
                project_id,
                running_since: now,
            });
        }
    }

    /// Persist and fan out an event that is about no one workspace (the collection list): tagged
    /// [`NO_PROJECT`], which `communication::socket::next_event` sends to every connection, subscribed to
    /// a workspace or not.
    pub fn emit_to_all(&self, event: Event) {
        self.emit(NO_PROJECT, event);
    }

    /// Hold while changing workspaces or collections and emitting what changed, so those events
    /// go out in the order the changes were stored: a `project_updated` snapshot can never
    /// overtake a newer one. Taken before the store lock, never inside it.
    pub(crate) fn workspace_changes(&self) -> std::sync::MutexGuard<'_, ()> {
        in_time::lock(&self.workspace_changes)
    }

    /// Hold from reading a View to telling what it is now, so that no client hears of one after its
    /// delete, and no change is written over another. Taken after [`App::clear_changes`], before the
    /// store lock.
    pub(crate) fn view_changes(&self) -> std::sync::MutexGuard<'_, ()> {
        in_time::lock(&self.view_changes)
    }

    /// Hold while merging and emitting Claude plan usage so concurrent turns/btws write and
    /// broadcast in one order. Taken before the store lock, never inside it.
    pub(crate) fn account_changes(&self) -> std::sync::MutexGuard<'_, ()> {
        in_time::lock(&self.account_changes)
    }

    /// Hold while updating and emitting a chat's CLI slash commands so updates stay ordered.
    /// Taken before the store lock, never inside it.
    pub(crate) fn commands_changes(&self) -> std::sync::MutexGuard<'_, ()> {
        in_time::lock(&self.commands_changes)
    }

    /// Hold while updating and emitting a window's permission mode so `chat_mode_updated` events
    /// go out in store order. Taken before the store lock, never inside it.
    pub(crate) fn mode_changes(&self) -> std::sync::MutexGuard<'_, ()> {
        in_time::lock(&self.mode_changes)
    }

    /// See the field.
    pub(crate) fn canvases_stored(
        &self,
    ) -> std::sync::MutexGuard<'_, std::collections::HashMap<ProjectId, u64>> {
        in_time::lock(&self.canvases_stored)
    }

    /// Hold while claiming a turn, ending one, or changing what a window holds while none runs in
    /// it (`chat.clear`, `turn.restore`, `node.delete`), so none of them acts on what another is
    /// just changing; and while changing a message and telling it, so that nobody hears of it after
    /// its delete. Taken before `turns` and store locks, never inside them.
    pub(crate) fn clear_changes(&self) -> std::sync::MutexGuard<'_, ()> {
        in_time::lock(&self.clear_changes)
    }

    /// Claim a turn slot for window `head` (`None`: a window whose first node does not exist yet,
    /// see [`TurnSlot::in_window`]): `busy` if that window already runs a turn, or if `max` turns
    /// run. The slot is free again once the returned guard drops.
    pub(crate) fn claim_turn(
        self: &Arc<Self>,
        head: Option<NodeId>,
        max: usize,
    ) -> Result<TurnSlot, RpcError> {
        let busy = |m: String| RpcError::new(ErrorCode::Busy, m);
        let mut turns = self.turns();
        self.not_stopping()?;
        if head.is_some() && turns.iter().any(|t| t.window_head == head) {
            return Err(busy(
                "this chat or branch already has a turn running".into(),
            ));
        }
        if turns.iter().filter(|t| t.parent.is_none()).count() >= max {
            return Err(busy(format!(
                "{max} chats reply already, the most that can at once: wait until one has ended"
            )));
        }
        Ok(self.add_turn(&mut turns, head, None))
    }

    /// A slot for an agent that the reply `parent` starts, unless that reply is over or was stopped,
    /// or `max` agents run.
    pub(crate) fn claim_agent(
        self: &Arc<Self>,
        parent: NodeId,
        max: usize,
    ) -> Result<TurnSlot, RpcError> {
        let busy = |m: String| RpcError::new(ErrorCode::Busy, m);
        let mut turns = self.turns();
        self.not_stopping()?;
        if !turns.iter().any(|t| t.starts == Some(parent) && !t.closed) {
            return Err(busy("the reply that asked for it is over".into()));
        }
        if turns.iter().filter(|t| t.parent.is_some()).count() >= max {
            return Err(busy(format!(
                "{max} agents run already, the most that can at once: wait until one has ended"
            )));
        }
        Ok(self.add_turn(&mut turns, None, Some(parent)))
    }

    fn add_turn(
        self: &Arc<Self>,
        turns: &mut Vec<ActiveTurn>,
        window_head: Option<NodeId>,
        parent: Option<NodeId>,
    ) -> TurnSlot {
        let cancel = Arc::new(Notify::new());
        turns.push(ActiveTurn {
            window_head,
            reply: None,
            cancel: cancel.clone(),
            parent,
            starts: None,
            closed: false,
        });
        TurnSlot {
            app: self.clone(),
            cancel,
        }
    }

    /// The reply `parent` is over: stops the agents it started, and it starts no more. Their turns
    /// end as after any Stop; nobody waits for that here.
    pub(crate) fn stop_agents(&self, parent: NodeId) {
        for t in self.turns().iter_mut() {
            t.closed |= t.starts == Some(parent);
            if t.parent == Some(parent) {
                t.cancel.notify_one();
            }
        }
    }

    /// An agent that the reply `parent` started runs.
    pub(crate) fn runs_agents(&self, parent: NodeId) -> bool {
        self.turns().iter().any(|t| t.parent == Some(parent))
    }

    /// `busy` once a stop was accepted ([`App::accept_stop`]). Asked with the lock held that counts
    /// what is to start.
    pub(crate) fn not_stopping(&self) -> Result<(), RpcError> {
        if self.stopping.load(Ordering::SeqCst) {
            return Err(RpcError::new(
                ErrorCode::Busy,
                "Clerse is restarting: try again in a moment",
            ));
        }
        Ok(())
    }

    /// `daemon.stop`: from here on nothing new starts. Refused while something runs, unless `force`.
    pub(crate) fn accept_stop(&self, force: bool) -> Result<(), RpcError> {
        let turns = self.turns(); // one stop at a time
        // First closed, then counted: what starts at this moment is refused or counted.
        let was = self.stopping.swap(true, Ordering::SeqCst);
        if !force && !was && self.work_beside(&turns).any() {
            self.stopping.store(false, Ordering::SeqCst);
            return Err(RpcError::new(
                ErrorCode::Busy,
                "something still runs (daemon.version says what)",
            ));
        }
        Ok(())
    }

    fn turns(&self) -> std::sync::MutexGuard<'_, Vec<ActiveTurn>> {
        self.turns.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// True while a turn is currently running in window `head`.
    pub(crate) fn is_window_busy(&self, head: NodeId) -> bool {
        self.turns().iter().any(|t| t.window_head == Some(head))
    }

    /// The reply that is written in the window `head`.
    pub(crate) fn reply_in(&self, head: NodeId) -> Option<NodeId> {
        let turns = self.turns();
        turns.iter().find(|t| t.window_head == Some(head))?.reply
    }

    /// All that runs now. The one place that says what counts as busy: an update stops the daemon
    /// only when this is nothing.
    pub(crate) fn work(&self) -> Work {
        self.work_beside(&self.turns())
    }

    /// [`App::work`] for who holds the lock of the turns.
    fn work_beside(&self, turns: &[ActiveTurn]) -> Work {
        fn count<T>(m: &Mutex<T>, len: impl Fn(&T) -> usize) -> u32 {
            len(&m.lock().unwrap_or_else(|e| e.into_inner())) as u32
        }
        let agents = turns.iter().filter(|t| t.parent.is_some()).count();
        Work {
            turns: (turns.len() - agents) as u32,
            asides: count(&self.asides, |a| a.len()),
            descriptions: count(&self.describing, |d| d.len()),
            shells: self.shells.count(),
            agents: self.agents_running.load(Ordering::SeqCst) + agents as u32,
        }
    }

    /// Stop the turn of window `head` and the agents it started, or every running turn when `None`.
    /// Returns `true` if at least one turn slot was found and notified. Always succeeds; the turn task
    /// does the cleanup. The slot stays taken until the turn drops its [`TurnSlot`].
    pub(crate) fn cancel_turns(&self, head: Option<NodeId>) -> bool {
        self.cancel(|t| head.is_none() || t.window_head == head)
    }

    /// [`App::cancel_turns`] for the turn that writes the reply `id`, or runs in the window that begins
    /// with it: found without the store and [`App::clear_changes`], which something slow can hold.
    pub(crate) fn cancel_turn_of(&self, id: NodeId) -> bool {
        self.cancel(|t| t.reply == Some(id) || t.window_head == Some(id))
    }

    fn cancel(&self, which: impl Fn(&ActiveTurn) -> bool) -> bool {
        let mut turns = self.turns();
        let mut notified = false;
        let mut stopped = vec![];
        for t in turns.iter_mut() {
            if which(t) {
                t.cancel.notify_one(); // stores a permit, so it works even if the reader isn't waiting yet
                t.closed = true;
                stopped.extend(t.starts);
                notified = true;
            }
        }
        for t in turns.iter() {
            if t.parent.is_some_and(|p| stopped.contains(&p)) {
                t.cancel.notify_one();
            }
        }
        notified
    }

    /// Stop what runs in the windows `heads` and wait until nothing does: `busy` when that takes
    /// until `by`. A message may be sent there right after, so a caller that needs them idle looks
    /// again under [`App::clear_changes`].
    pub(crate) async fn stop_turns(
        &self,
        heads: &[NodeId],
        by: tokio::time::Instant,
    ) -> Result<(), RpcError> {
        let idle = async {
            loop {
                // Listening before the look: a turn that ends in between is not missed.
                let mut ended = std::pin::pin!(self.turn_ended.notified());
                ended.as_mut().enable();
                let mut running = false;
                for &h in heads {
                    running |= self.cancel_turns(Some(h));
                }
                if !running {
                    return;
                }
                ended.await;
            }
        };
        tokio::time::timeout_at(by, idle).await.map_err(|_| {
            RpcError::new(
                ErrorCode::Busy,
                "the running turn did not stop in time: try again",
            )
        })
    }

    /// A deleted branch is back, and the message sent in its place meanwhile can be a window of its own
    /// now: each running turn goes with its reply, so that a Stop finds it, and the window it was in is
    /// free. Under [`App::clear_changes`], with the change.
    pub(crate) fn windows_changed(&self) {
        let replies: Vec<_> = self.turns().iter().filter_map(|t| t.reply).collect();
        for reply in replies {
            let head = self.window_of(reply);
            let mut turns = self.turns();
            if let Some(t) = turns.iter_mut().find(|t| t.reply == Some(reply)) {
                t.window_head = head.or(t.window_head);
            }
        }
    }

    /// The head of the window `reply` is in; `None`, and said so, if it cannot be read.
    fn window_of(&self, reply: NodeId) -> Option<NodeId> {
        self.store.window_head(reply).unwrap_or_else(|e| {
            eprintln!("clerse-daemon: could not read the window of node {reply}: {e}");
            None
        })
    }

    /// The windows among `nodes` (their heads) that run a turn.
    pub(crate) fn busy_windows(&self, nodes: &std::collections::HashSet<NodeId>) -> Vec<NodeId> {
        let turns = self.turns();
        (turns.iter().filter_map(|t| t.window_head))
            .filter(|h| nodes.contains(h))
            .collect()
    }

    pub fn spawn(&self, fut: impl Future<Output = ()> + Send + 'static) {
        let mut tasks = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        // Reap finished tasks so a long-lived daemon doesn't accumulate them.
        while tasks.try_join_next().is_some() {}
        tasks.spawn(fut);
    }

    /// An app over `store` with nothing running, no CLI and no folder of its own.
    fn idle(store: data::store::Store) -> Self {
        Self {
            store,
            _data_lock: None,
            started_at: data::store::now_ms(),
            program: None,
            perms: control::permissions::Permissions::default(),
            events: broadcast::channel(EVENTS_KEPT).0,
            workspace_changes: Mutex::new(()),
            view_changes: Mutex::new(()),
            account_changes: Mutex::new(()),
            commands_changes: Mutex::new(()),
            mode_changes: Mutex::new(()),
            clear_changes: Mutex::new(()),
            canvases_stored: Default::default(),
            undo_order: Default::default(),
            activity: Mutex::new(Default::default()),
            turns: Mutex::new(Default::default()),
            turn_ended: Notify::new(),
            asides: Mutex::new(Default::default()),
            describing: Mutex::new(Default::default()),
            stop: Notify::new(),
            worked: Notify::new(),
            stopping: AtomicBool::new(false),
            live: Default::default(),
            shells: Default::default(),
            agents_running: Default::default(),
            folder_files: Default::default(),
            looking: Default::default(),
            folder_answered: Notify::new(),
            limits_asked: Default::default(),
            models_asked: Default::default(),
            contexts_asked: Default::default(),
            agent_server: None,
            agent_keys: Default::default(),
            claude_bin: PathBuf::new(),
            codex_bin: None,
            agy_bin: None,
            codex: Default::default(),
            agy: Default::default(),
            transcripts_dir: PathBuf::new(),
            data_dir: PathBuf::new(),
            tasks: Mutex::new(JoinSet::new()),
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(store: data::store::Store) -> Arc<Self> {
        Arc::new(Self {
            data_dir: std::env::temp_dir(),
            ..Self::idle(store)
        })
    }
}

/// A running daemon. Dropping it does not stop it; call [`Handle::shutdown`].
pub struct Handle {
    app: Arc<App>,
    /// One per socket.
    accept: Vec<tokio::task::JoinHandle<()>>,
    sockets: Vec<PathBuf>,
    /// Exclusive lock on `<socket>.lock`, held for the daemon's lifetime (released on drop).
    _lock: std::fs::File,
}

impl Handle {
    /// Waits until a client asks the daemon to stop (`daemon.stop`).
    pub async fn stop_asked(&self) {
        self.app.stop.notified().await;
    }

    /// Stop accepting, drop every connection, turn and parked session (which kills their processes),
    /// remove the socket.
    pub async fn shutdown(self) {
        for accept in self.accept {
            accept.abort();
            let _ = accept.await;
        }
        let mut tasks =
            std::mem::take(&mut *self.app.tasks.lock().unwrap_or_else(|e| e.into_inner()));
        tasks.shutdown().await;
        // A turn stopped mid-block: keep the text its clients were shown.
        if let Err(e) = self.app.store.flush_live_text() {
            eprintln!("clerse-daemon: could not save streamed text: {e}");
        }
        for socket in &self.sockets {
            let _ = std::fs::remove_file(socket);
        }
    }
}

/// Claim the socket and the DB, open it, recover from a crash, and start serving in the background.
pub async fn start(config: Config) -> io::Result<Handle> {
    // Claimed first: a second daemon must fail here, before it can touch (and "recover") the DB
    // of a running one. Listening last: a client that connects has a daemon with its data open,
    // never one about to refuse it.
    let lock = communication::socket::claim(&config.socket).await?;
    for login in [
        drivers::claude::CONFIG_DIR_ENV,
        drivers::codex::command::HOME_ENV,
    ] {
        if std::env::var_os(login).is_some_and(|v| !v.is_empty()) {
            eprintln!(
                "clerse-daemon: {login} is set here but not used: an account has its CLI's \
                 default folder unless `account.update` gives it another"
            );
        }
    }
    let data_dir = (config.db_path.parent()).map_or_else(PathBuf::new, PathBuf::from);
    create_private_dir(&data_dir, 0o700)?;
    let data_lock = lock::claim_data(&config.db_path, &config.socket).await?;
    let store = open_store(&config)?;
    let agents = config.agent_tools.and_then(|program| {
        communication::agent_socket::open(&program, &config.socket)
            .inspect_err(|e| eprintln!("clerse-daemon: chats cannot start agents: {e}"))
            .ok()
    });
    let (agent_server, agent_listener) = agents.unzip();
    let listener = communication::socket::listen(&config.socket)?;
    let app = Arc::new(App {
        _data_lock: Some(data_lock),
        program: program::Program::this(),
        agent_server,
        claude_bin: config.claude_bin,
        codex_bin: config.codex_bin,
        agy_bin: config.agy_bin,
        transcripts_dir: config.transcripts_dir,
        data_dir,
        ..App::idle(store)
    });
    features::transcripts::sweep_now(&app);
    features::transcripts::spawn_hourly_sweep(&app);
    app.spawn(memory::give_back(app.clone()));
    app.spawn(execution::reply::save_running(app.clone()));
    app.worked.notify_one(); // what the start needed
    drivers::codex::remove_old_files(&app);
    features::accounts::add_found(&app);
    features::accounts::tell_news(&app);
    use communication::{agent_socket, socket};
    let mut sockets = vec![config.socket];
    let mut accept = vec![tokio::spawn(socket::accept_loop(
        app.clone(),
        listener,
        socket::serve,
    ))];
    if let (Some(server), Some(listener)) = (&app.agent_server, agent_listener) {
        sockets.push(server.socket.clone().into());
        let serve = agent_socket::serve;
        accept.push(tokio::spawn(socket::accept_loop(
            app.clone(),
            listener,
            serve,
        )));
    }
    Ok(Handle {
        app,
        accept,
        sockets,
        _lock: lock,
    })
}

fn open_store(config: &Config) -> io::Result<data::store::Store> {
    // Create the file ourselves so it is never world-readable, even briefly.
    let path = &config.db_path;
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| lock::named(path, e))?;
    }
    let failed = |e: rusqlite::Error| {
        let why = e.to_string();
        let file = path.display().to_string();
        io::Error::other(if why.contains(&file) {
            why
        } else {
            format!("Clerse can't use {file}: {why}")
        })
    };
    let store = data::store::Store::open(path).map_err(failed)?;
    for suffix in ["", "-wal", "-shm"] {
        let mut p = config.db_path.clone().into_os_string();
        p.push(suffix);
        let p = PathBuf::from(p);
        if p.exists() {
            private(&p, 0o600)?;
        }
    }
    let ended = store.fail_streaming_nodes().map_err(failed)?;
    if ended > 0 {
        eprintln!("clerse-daemon: marked {ended} interrupted turn(s) as error");
    }
    let now = data::store::now_ms();
    (store.end_agents(None, AgentStatus::Stopped, now)).map_err(failed)?;
    store.settle_shells(now).map_err(failed)?;
    let ended = store.fail_streaming_asides().map_err(failed)?;
    if ended > 0 {
        eprintln!("clerse-daemon: marked {ended} interrupted side question(s) as error");
    }
    Ok(store)
}

/// Create `dir` (and parents) if missing; restrict it to `mode` only if *we* created it.
/// A pre-existing dir may be a user's own (e.g. `CLERSE_SOCKET=$HOME/c.sock`): never chmod those.
pub(crate) fn create_private_dir(dir: &std::path::Path, mode: u32) -> io::Result<()> {
    if dir.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir).map_err(|e| lock::named(dir, e))?;
    private(dir, mode)
}

/// chmod. No-op off unix.
pub(crate) fn private(path: &std::path::Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    }
    let _ = (path, mode);
    Ok(())
}

/// Run until SIGINT, SIGTERM or a client's `daemon.stop`.
pub async fn run(config: Config) -> io::Result<()> {
    let socket = config.socket.clone();
    let handle = start(config).await?;
    eprintln!("clerse-daemon: listening on {}", socket.display());
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
        _ = handle.stop_asked() => {}
    }
    eprintln!("clerse-daemon: shutting down");
    handle.shutdown().await;
    Ok(())
}

/// What an event carries that has a row of its own: (the object, its field). Logged as well, every
/// change of a reply would keep all of the reply so far once more, and every click on a View its
/// picture or file.
const STORED_ELSEWHERE: [(&str, &str); 8] = [
    ("/node", "content"),
    ("/aside", "content"),
    ("/view", "item"),
    ("/view", "call"),
    ("", "text"),
    ("", "input"),
    ("", "content"),
    ("", "files"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_deltas_reach_subscribers_without_an_events_row() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("e.db");
        let app = App::for_test(data::store::Store::open(&db).unwrap());
        let mut events = app.events.subscribe();
        app.emit(
            1,
            Event::AssistantDelta {
                node_id: 7,
                text: "a".into(),
                offset: None,
            },
        );
        app.emit(
            1,
            Event::AsideDelta {
                aside_id: 3,
                text: "b".into(),
                offset: None,
            },
        );
        app.emit(1, Event::NodeDeleted { node_id: 7 });
        for _ in 0..3 {
            assert!(events.try_recv().is_ok(), "every event is fanned out");
        }
        let kinds: Vec<String> = rusqlite::Connection::open(&db)
            .unwrap()
            .prepare("SELECT kind FROM events")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(kinds, ["node_deleted"]);
    }

    /// Else each change of a reply would keep the whole reply once more.
    #[test]
    fn the_log_does_not_repeat_what_has_a_row_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("e.db");
        let app = App::for_test(data::store::Store::open(&db).unwrap());
        app.emit(
            1,
            Event::ToolResult {
                node_id: 7,
                tool_use_id: "t1".into(),
                content: "long output".into(),
                is_error: false,
                stopped: None,
                finished_at: None,
                files: vec![],
            },
        );
        let logged: String = rusqlite::Connection::open(&db)
            .unwrap()
            .query_row("SELECT payload_json FROM events", [], |r| r.get(0))
            .unwrap();
        assert!(!logged.contains("long output"), "{logged}");
        assert!(logged.contains("t1"), "{logged}");
    }

    /// Each change of what runs is told, and a new version of a reply that goes on is none.
    #[test]
    fn a_workspace_runs_since_its_oldest_running_reply() {
        use clerse_protocol::{NodeContent, Role};
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("a.db");
        let app = App::for_test(data::store::Store::open(&db).unwrap());
        let db = rusqlite::Connection::open(&db).unwrap();
        let project = app.store.add_project("/p", "p").unwrap().id;
        let mut heard = app.events.subscribe();
        let mut told = || {
            let events = std::iter::from_fn(|| heard.try_recv().ok());
            let since = events.filter_map(|(_, e)| match *e {
                Event::ProjectActivity { running_since, .. } => Some(running_since),
                _ => None,
            });
            since.collect::<Vec<_>>()
        };
        let change = |mut node: clerse_protocol::Node, status| {
            node.status = status;
            app.store.save_node(&node).unwrap();
            app.emit(project, Event::NodeUpdated { node: node.clone() });
            node
        };
        let reply = |made: i64| {
            let (role, content) = (Role::Assistant, NodeContent::default());
            let mut node = (app.store)
                .insert_node(project, None, role, NodeStatus::Streaming, content)
                .unwrap();
            node.created_at = made;
            let sql = "UPDATE nodes SET created_at = ?2 WHERE id = ?1";
            db.execute(sql, [node.id, made]).unwrap();
            app.emit(project, Event::NodeCreated { node: node.clone() });
            node
        };
        let first = reply(10);
        assert_eq!(told(), [Some(10)]);
        let second = reply(20);
        change(first.clone(), NodeStatus::Streaming);
        change(second.clone(), NodeStatus::Streaming);
        assert_eq!(told(), [], "nothing new");
        change(first, NodeStatus::Done);
        assert_eq!(told(), [Some(20)]);
        change(second, NodeStatus::Done);
        assert_eq!(told(), [None]);
    }
}
