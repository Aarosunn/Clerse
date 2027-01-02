//! The Clerse daemon: owns the conversation DAG in SQLite, drives the CLIs, bridges permission
//! prompts, and serves the `clerse_protocol` API on a Unix socket.

/// The standard `eprintln!` panics when it cannot write, this one goes on: `daemon.log` is on the
/// disk of the data, and when that is full, a turn must still tell the user that a save failed.
#[macro_export]
macro_rules! eprintln {
    ($($line:tt)*) => {
        $crate::log::line(::std::format_args!($($line)*))
    };
}

mod bridge;
mod communication;
mod control;
mod data;
mod drivers;
mod errors;
mod execution;
mod features;
mod in_time;
#[cfg(target_os = "linux")]
mod install;
use data::store::{Change, DbResult, Thing};
use execution::start::AgentLimits;
use in_time::{InOrder, LockOrder};
mod lock;
#[doc(hidden)]
pub mod log;
pub mod memory;
mod program;

use clerse_protocol::{
    AgentStatus, ErrorCode, Event, EventMsg, Machine, NodeId, NodeStatus, ProjectId, RpcError, Work,
};
use std::collections::HashSet;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{Notify, broadcast, oneshot};
use tokio::task::JoinSet;

pub use bridge::connect;
pub use communication::agent_socket::{RELAY_ARG, relay as relay_agent_tools};
pub use drivers::process::guard::{GUARD_ARG, guard_with, run as guard};
pub use drivers::process::scrub_inherited_env as scrub_claude_env;
pub use drivers::{acp::command::found as find_agy, codex::command::found as find_codex};
pub use features::open_sessions::others_with_session_open;
pub use features::transcripts::transcripts_dir;
pub use features::trash::Trash;
#[cfg(target_os = "linux")]
pub use install::install;

/// Not v0.1.0's `clerse.db` (ADR 0027).
pub const DB_FILE: &str = "canvas.db";

pub type FindBin = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;

pub struct Config {
    pub socket: PathBuf,
    pub db_path: PathBuf,
    pub clerse_home: PathBuf,
    pub claude_bin: PathBuf,
    pub codex_bin: Option<PathBuf>,
    pub find_agy: FindBin,
    pub transcripts_dir: PathBuf,
    pub trash: Option<Trash>,
    pub agent_tools: Option<PathBuf>,
}

const KEEPER: &str = "clerse-shells";

pub(crate) const NO_PROJECT: ProjectId = 0;

pub(crate) const EVENTS_KEPT: usize = if cfg!(test) { 64 } else { 4096 };

pub(crate) struct App {
    pub(crate) uploads: features::uploads::Uploads,
    pub store: data::store::Store,
    /// After `store`: fields drop in order, so the database is closed before the lock goes.
    _data_lock: Option<std::fs::File>,
    pub perms: control::permissions::Permissions,
    pub events: broadcast::Sender<(ProjectId, Arc<EventMsg>)>,
    numbers: Mutex<data::store::Numbers>,
    pub(crate) at_work: communication::socket::AtWork,
    workspace_changes: Mutex<()>,
    account_changes: Mutex<()>,
    commands_changes: Mutex<()>,
    mode_changes: Mutex<()>,
    clear_changes: Mutex<()>,
    link_changes: Mutex<()>,
    pub(crate) looked_at: features::canvas_chats::LookedAt,
    pub(crate) canvases_stored: Mutex<std::collections::HashMap<ProjectId, u64>>,
    pub(crate) undo_order: tokio::sync::Mutex<()>,
    activity: Mutex<std::collections::HashMap<ProjectId, Option<i64>>>,
    turns: Mutex<Vec<ActiveTurn>>,
    turn_ended: Notify,
    pub(crate) inbox_changed: Notify,
    user_first: execution::inbox::UserFirst,
    pub(crate) inbox_asks: features::inbox::FolderAsks,
    pub(crate) asides: Mutex<std::collections::HashMap<clerse_protocol::AsideId, Arc<Notify>>>,
    pub(crate) describing: Mutex<std::collections::HashSet<NodeId>>,
    pub(crate) stop: Notify,
    pub(crate) worked: Notify,
    stopping: AtomicBool,
    pub(crate) live: execution::pool::Pool,
    pub(crate) shells: features::shells::Shells,
    pub(crate) terminals: Arc<features::terminals::Terminals>,
    pub(crate) agents_running: Arc<AtomicU32>,
    pub(crate) quiet: features::quiet::Quiet,
    pub(crate) remotes: features::remote::Remotes,
    pub(crate) folder_files: features::folder::Known,
    pub(crate) folder_paths: in_time::Late,
    pub(crate) changing: features::changed::Running,
    pub(crate) folder_edits: features::same_folder::Edits,
    pub(crate) looking: in_time::Late,
    pub(crate) far: features::far::Far,
    pub(crate) copies_read: tokio::sync::Mutex<i64>,
    pub(crate) copies_merging: tokio::sync::Mutex<()>,
    pub(crate) links: in_time::Late,
    pub(crate) session_files: Mutex<features::session_files::OfEachProject>,
    pub(crate) folder_answered: Notify,
    pub(crate) limits_asked: features::usage::Asked,
    pub(crate) models_asked: features::models::Asked,
    pub(crate) contexts_asked: Mutex<std::collections::HashSet<NodeId>>,
    pub(crate) agent_server: Option<communication::agent_socket::Server>,
    pub(crate) agent_keys: Arc<communication::agent_socket::Keys>,
    pub(crate) window_key: Option<String>,
    pub(crate) machine: Option<Machine>,
    pub(crate) apps: communication::socket::Apps,
    pub(crate) at_the_door: Mutex<std::collections::VecDeque<oneshot::Sender<()>>>,
    pub claude_bin: PathBuf,
    pub codex_bin: Option<PathBuf>,
    pub(crate) find_agy: FindBin,
    pub(crate) codex: drivers::codex::shared::Connections,
    pub(crate) agy: drivers::acp::shared::Connections,
    pub transcripts_dir: PathBuf,
    pub(crate) trash: Option<Trash>,
    pub data_dir: PathBuf,
    pub(crate) clerse_home: PathBuf,
    pub(crate) started_at: i64,
    pub(crate) program: Option<program::Program>,
    tasks: Mutex<JoinSet<()>>,
}

struct ActiveTurn {
    window_head: Option<NodeId>,
    reply: Option<NodeId>,
    cancel: Arc<Notify>,
    parent: Option<NodeId>,
    reports_after: Option<NodeId>,
    starts_agents: bool,
    closed: bool,
}

impl ActiveTurn {
    fn starts_for(&self, reply: NodeId) -> bool {
        self.starts_agents && self.reply == Some(reply)
    }
}

pub(crate) struct Helper {
    pub started_by: NodeId,
    pub reply: Option<NodeId>,
    pub cancel: Arc<Notify>,
}

pub(crate) const STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

pub(crate) struct TurnSlot {
    app: Arc<App>,
    pub(crate) cancel: Arc<Notify>,
}

impl TurnSlot {
    pub(crate) fn writes(&self, reply: NodeId) {
        let head = self.app.window_of(reply);
        let mut turns = self.app.turns();
        if let Some(t) = turns.iter_mut().find(|t| self.is(t)) {
            t.reply = Some(reply);
            t.window_head = head;
        }
    }

    pub(crate) fn window(&self) -> Option<NodeId> {
        self.app.turns().iter().find(|t| self.is(t))?.window_head
    }

    pub(crate) fn starts_agents(&self) {
        let mut turns = self.app.turns();
        if let Some(t) = turns.iter_mut().find(|t| self.is(t)) {
            t.starts_agents = true;
        }
    }

    pub(crate) fn reports_after(&self, reply: NodeId) {
        let mut turns = self.app.turns();
        if let Some(t) = turns.iter_mut().find(|t| self.is(t)) {
            t.reports_after = Some(reply);
        }
    }

    fn is(&self, t: &ActiveTurn) -> bool {
        Arc::ptr_eq(&t.cancel, &self.cancel)
    }
}

impl Drop for TurnSlot {
    fn drop(&mut self) {
        if let Some(head) = self.window() {
            self.app.user_first.turn_ended_in(head);
        }
        self.app.turns().retain(|t| !self.is(t));
        self.app.turn_ended.notify_waiters();
        features::shells::turn_over(&self.app);
    }
}

impl App {
    pub(crate) fn emit(&self, project_id: ProjectId, msg: impl Into<EventMsg>) {
        let mut msg = msg.into();
        if let Event::NodeCreated { node } | Event::NodeUpdated { node } = &msg.event {
            msg.from_agent = node.content.agent_id;
        }
        let event = &msg.event;
        // Not logged: text deltas (ADR 0021), terminals (0050), the link of remote control (0051).
        if !matches!(
            event,
            Event::AssistantDelta { .. }
                | Event::ThinkingDelta { .. }
                | Event::ToolComing { .. }
                | Event::ToolOutput { .. }
                | Event::AsideDelta { .. }
                | Event::ChatRemoteControlUpdated { .. }
                | Event::TerminalUpdated { .. }
                | Event::TerminalClosed { .. }
        ) {
            self.log_event(event);
            self.worked.notify_one();
        }
        let node_change = matches!(
            event,
            Event::NodeCreated { .. } | Event::NodeUpdated { .. } | Event::NodeDeleted { .. }
        );
        let goes_on = match event {
            Event::NodeUpdated { node } if node.status == NodeStatus::Streaming => {
                Some(node.created_at)
            }
            _ => None,
        };
        let change = features::missed::change_by(self, project_id, event);
        {
            let mut numbers = self.numbers();
            msg.n = numbers.give(&self.store, change);
            let _ = self.events.send((project_id, Arc::new(msg)));
        }
        if node_change && project_id != NO_PROJECT {
            self.note_activity(project_id, goes_on);
        }
    }

    pub(crate) fn numbers(&self) -> InOrder<std::sync::MutexGuard<'_, data::store::Numbers>> {
        in_time::in_order(LockOrder::Numbers, || in_time::lock(&self.numbers))
    }

    pub(crate) fn lose_places(&self) {
        self.numbers().lose_places();
    }

    pub(crate) fn note(&self, thing: Thing, project: ProjectId) {
        let change = Change::Stored(vec![(thing, project)]);
        self.numbers().give(&self.store, change);
    }

    pub(crate) fn next_number(&self) -> Result<u64, clerse_protocol::RpcError> {
        let next = self.numbers().next(&self.store).map_err(errors::internal)?;
        next.ok_or_else(|| errors::internal("the daemon ends"))
    }

    pub(crate) fn stands_at(&self) -> clerse_protocol::Place {
        self.numbers().at()
    }

    fn log_event(&self, event: &Event) {
        let mut v = serde_json::to_value(event).expect("events serialize");
        if !matches!(event, Event::ControlRequest(_)) {
            for (within, field) in STORED_ELSEWHERE {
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

    fn note_activity(&self, project_id: ProjectId, goes_on: Option<i64>) {
        let mut sent = self
            .activity
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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

    pub(crate) fn emit_to_all(&self, event: Event) {
        self.emit(NO_PROJECT, event);
    }

    pub(crate) fn workspace_changes(&self) -> InOrder<std::sync::MutexGuard<'_, ()>> {
        in_time::in_order(LockOrder::Workspaces, || {
            in_time::lock(&self.workspace_changes)
        })
    }

    pub(crate) fn view_changes(
        &self,
    ) -> InOrder<std::sync::MutexGuard<'_, std::collections::HashMap<clerse_protocol::ViewId, u64>>>
    {
        self.store.view_changes()
    }

    pub(crate) fn account_changes(&self) -> InOrder<std::sync::MutexGuard<'_, ()>> {
        in_time::in_order(LockOrder::Accounts, || in_time::lock(&self.account_changes))
    }

    pub(crate) fn commands_changes(&self) -> InOrder<std::sync::MutexGuard<'_, ()>> {
        in_time::in_order(LockOrder::Commands, || {
            in_time::lock(&self.commands_changes)
        })
    }

    pub(crate) fn mode_changes(&self) -> InOrder<std::sync::MutexGuard<'_, ()>> {
        in_time::in_order(LockOrder::Modes, || in_time::lock(&self.mode_changes))
    }

    pub(crate) fn canvases_stored(
        &self,
    ) -> InOrder<std::sync::MutexGuard<'_, std::collections::HashMap<ProjectId, u64>>> {
        in_time::in_order(LockOrder::Canvases, || in_time::lock(&self.canvases_stored))
    }

    pub(crate) fn clear_changes(&self) -> InOrder<std::sync::MutexGuard<'_, ()>> {
        in_time::in_order(LockOrder::Clear, || in_time::lock(&self.clear_changes))
    }

    pub(crate) fn link_changes(&self) -> InOrder<std::sync::MutexGuard<'_, ()>> {
        in_time::in_order(LockOrder::Links, || in_time::lock(&self.link_changes))
    }

    pub(crate) fn claim_turn(
        self: &Arc<Self>,
        head: Option<NodeId>,
        max: usize,
    ) -> Result<TurnSlot, RpcError> {
        let busy = |m: String| RpcError::new(ErrorCode::Busy, m);
        if head.is_some() {
            self.find_windows()?;
        }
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

    pub(crate) fn claim_agent(
        self: &Arc<Self>,
        parent: NodeId,
        limits: AgentLimits,
    ) -> Result<TurnSlot, RpcError> {
        const WAIT: &str = "the most that can at once: wait until one has ended";
        let busy = |m: String| RpcError::new(ErrorCode::Busy, m);
        let _clear_order = self.clear_changes();
        let of_this_chat = self.agent_parents_in_chat_of(parent)?;
        let mut turns = self.turns();
        self.not_stopping()?;
        if !turns.iter().any(|t| t.starts_for(parent) && !t.closed) {
            return Err(busy("the reply that asked for it is over".into()));
        }
        let parents = || turns.iter().filter_map(|t| t.parent);
        let in_chat = parents().filter(|p| of_this_chat.contains(p)).count();
        for (running, most, each, here) in [
            (in_chat, limits.in_chat, "in one chat", "in this chat"),
            (
                parents().count(),
                limits.in_all,
                "in all chats",
                "in all chats",
            ),
        ] {
            if running >= most {
                return Err(busy(match most {
                    0 => format!("no agent may start: the user has set the most {each} to 0"),
                    1 => format!("1 agent runs already {here}, {WAIT}"),
                    _ => format!("{most} agents run already {here}, {WAIT}"),
                }));
            }
        }
        Ok(self.add_turn(&mut turns, None, Some(parent)))
    }

    fn agent_parents_in_chat_of(&self, reply: NodeId) -> Result<HashSet<NodeId>, RpcError> {
        let chat = features::mode::window_head(&self.store, reply)?;
        let parents: HashSet<_> = self.turns().iter().filter_map(|t| t.parent).collect();
        let mut in_chat = HashSet::from([reply]);
        for parent in parents {
            if self.store.window_head(parent).map_err(errors::internal)? == Some(chat) {
                in_chat.insert(parent);
            }
        }
        Ok(in_chat)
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
            reports_after: None,
            starts_agents: false,
            closed: false,
        });
        TurnSlot {
            app: self.clone(),
            cancel,
        }
    }

    pub(crate) fn close_starts(&self, reply: NodeId) {
        for t in self.turns().iter_mut() {
            t.closed |= t.starts_for(reply);
        }
    }

    pub(crate) fn while_it_runs<T>(&self, reply: NodeId, work: impl FnOnce() -> T) -> Option<T> {
        let turns = self.turns();
        let runs = turns.iter().any(|t| t.starts_for(reply) && !t.closed);
        runs.then(work)
    }

    pub(crate) fn helpers(&self) -> Vec<Helper> {
        let helper = |t: &ActiveTurn| {
            Some(Helper {
                started_by: t.parent?,
                reply: t.reply,
                cancel: t.cancel.clone(),
            })
        };
        self.turns().iter().filter_map(helper).collect()
    }

    pub(crate) fn stop_helper(&self, helper: &Helper) {
        self.cancel(|t| Arc::ptr_eq(&t.cancel, &helper.cancel));
    }

    pub(crate) fn is_helper_told_to_end(&self, reply: NodeId) -> bool {
        let turns = self.turns();
        turns.iter().any(|t| t.reply == Some(reply) && t.closed)
    }

    pub(crate) fn stop_helpers(
        &self,
        started_by: impl Fn(NodeId) -> DbResult<bool>,
    ) -> Result<(), RpcError> {
        let mut all = Ok(());
        for helper in self.helpers() {
            match started_by(helper.started_by) {
                Ok(true) => self.stop_helper(&helper),
                Ok(false) => {}
                Err(e) => {
                    let why = format!("an agent may still run there, its chat cannot be read: {e}");
                    all = Err(errors::internal(why));
                }
            }
        }
        all
    }

    pub(crate) fn stop_helpers_in_window_of(&self, node: NodeId) -> Result<(), RpcError> {
        let head = |id| self.store.window_head(id);
        self.stop_helpers(|reply| Ok(head(reply)? == head(node)?))
    }

    pub(crate) fn runs_agents(&self, parent: NodeId) -> bool {
        self.turns().iter().any(|t| t.parent == Some(parent))
    }

    pub(crate) fn not_stopping(&self) -> Result<(), RpcError> {
        if self.stopping.load(Ordering::SeqCst) {
            return Err(RpcError::new(
                ErrorCode::Busy,
                "Clerse is restarting: try again in a moment",
            ));
        }
        Ok(())
    }

    pub(crate) fn accept_stop(&self, force: bool) -> Result<(), RpcError> {
        let turns = self.turns();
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

    fn turns(&self) -> InOrder<std::sync::MutexGuard<'_, Vec<ActiveTurn>>> {
        in_time::in_order(LockOrder::Turns, || {
            self.turns
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        })
    }

    pub(crate) fn is_window_busy(&self, head: NodeId) -> Result<bool, RpcError> {
        self.find_windows()?;
        Ok(self.turns().iter().any(|t| t.window_head == Some(head)))
    }

    pub(crate) fn reply_in(&self, head: NodeId) -> Option<NodeId> {
        let turns = self.turns();
        turns.iter().find(|t| t.window_head == Some(head))?.reply
    }

    pub(crate) fn replies(&self) -> Vec<NodeId> {
        self.turns().iter().filter_map(|t| t.reply).collect()
    }

    pub(crate) fn work(&self) -> Work {
        self.work_beside(&self.turns())
    }

    fn work_beside(&self, turns: &[ActiveTurn]) -> Work {
        fn count<T>(m: &Mutex<T>, len: impl Fn(&T) -> usize) -> u32 {
            len(&m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)) as u32
        }
        let agents = turns.iter().filter(|t| t.parent.is_some()).count();
        Work {
            turns: (turns.len() - agents) as u32,
            asides: count(&self.asides, std::collections::HashMap::len),
            descriptions: count(&self.describing, std::collections::HashSet::len),
            shells: self.shells.count(),
            agents: self.agents_running.load(Ordering::SeqCst) + agents as u32,
        }
    }

    pub(crate) fn cancel_turns(&self, head: Option<NodeId>) -> bool {
        self.cancel(|t| head.is_none() || t.window_head == head)
    }

    pub(crate) fn windows_replying_at(&self, node: Option<NodeId>) -> Vec<NodeId> {
        let replying = |node: Option<NodeId>| -> Vec<NodeId> {
            let turns = self.turns();
            let own = turns.iter().filter(|t| t.parent.is_none());
            own.filter(|t| node.is_none() || t.reply == node || t.window_head == node)
                .filter_map(|t| t.window_head)
                .collect()
        };
        let found = replying(node);
        match node {
            Some(id) if found.is_empty() => {
                let head = crate::features::mode::window_head(&self.store, id);
                head.map_or(vec![], |head| replying(Some(head)))
            }
            _ => found,
        }
    }

    pub(crate) fn is_told_to_end(&self, head: NodeId) -> bool {
        let turns = self.turns();
        turns
            .iter()
            .any(|t| t.window_head == Some(head) && t.closed)
    }

    pub(crate) fn cancel_turn_of(&self, id: NodeId) -> bool {
        self.cancel(|t| t.reply == Some(id) || t.window_head == Some(id))
    }

    pub(crate) fn cancel_reports(&self, after: impl Fn(NodeId) -> bool) {
        self.cancel(|t| t.reports_after.is_some_and(&after));
    }

    fn cancel(&self, which: impl Fn(&ActiveTurn) -> bool) -> bool {
        let mut notified = false;
        for t in self.turns().iter_mut().filter(|t| which(t)) {
            t.cancel.notify_one();
            t.closed = true;
            notified = true;
        }
        notified
    }

    pub(crate) async fn stop_turns(
        &self,
        heads: &[NodeId],
        by: tokio::time::Instant,
    ) -> Result<(), RpcError> {
        let idle = async {
            loop {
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

    pub(crate) fn windows_changed(&self) {
        for reply in self.replies() {
            let head = self.window_of(reply);
            let mut turns = self.turns();
            if let Some(t) = turns.iter_mut().find(|t| t.reply == Some(reply)) {
                t.window_head = head;
            }
        }
    }

    pub(crate) fn find_windows(&self) -> Result<(), RpcError> {
        let unknown = |t: &ActiveTurn| t.reply.filter(|_| t.window_head.is_none());
        let replies: Vec<_> = self.turns().iter().filter_map(unknown).collect();
        let mut all = Ok(());
        for reply in replies {
            match self.store.window_head(reply) {
                Ok(head) => {
                    let mut turns = self.turns();
                    if let Some(t) = turns.iter_mut().find(|t| t.reply == Some(reply)) {
                        t.window_head = head;
                    }
                }
                Err(e) => {
                    let why = format!("a reply may still run there, its chat cannot be read: {e}");
                    all = Err(errors::internal(why));
                }
            }
        }
        all
    }

    fn window_of(&self, reply: NodeId) -> Option<NodeId> {
        self.store.window_head(reply).unwrap_or_else(|e| {
            eprintln!("clerse-daemon: could not read the window of node {reply}: {e}");
            None
        })
    }

    pub(crate) fn working_nodes(&self) -> Vec<NodeId> {
        let turns = self.turns();
        (turns.iter().filter_map(|t| t.window_head.or(t.reply))).collect()
    }

    pub(crate) fn busy_windows(&self, nodes: &std::collections::HashSet<NodeId>) -> Vec<NodeId> {
        let turns = self.turns();
        (turns.iter().filter_map(|t| t.window_head))
            .filter(|h| nodes.contains(h))
            .collect()
    }

    pub(crate) fn spawn(&self, fut: impl Future<Output = ()> + Send + 'static) {
        let mut tasks = self
            .tasks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while tasks.try_join_next().is_some() {}
        tasks.spawn(fut);
    }

    fn idle(store: data::store::Store, numbers: data::store::Numbers) -> Self {
        Self {
            uploads: Default::default(),
            store,
            numbers: Mutex::new(numbers),
            at_work: Default::default(),
            _data_lock: None,
            started_at: data::store::now_ms(),
            program: None,
            perms: control::permissions::Permissions::default(),
            events: broadcast::channel(EVENTS_KEPT).0,
            workspace_changes: Mutex::new(()),
            account_changes: Mutex::new(()),
            commands_changes: Mutex::new(()),
            mode_changes: Mutex::new(()),
            clear_changes: Mutex::new(()),
            link_changes: Mutex::new(()),
            looked_at: Default::default(),
            canvases_stored: Default::default(),
            undo_order: Default::default(),
            activity: Mutex::new(Default::default()),
            turns: Mutex::new(Default::default()),
            turn_ended: Notify::new(),
            inbox_changed: Notify::new(),
            user_first: Default::default(),
            inbox_asks: Default::default(),
            asides: Mutex::new(Default::default()),
            describing: Mutex::new(Default::default()),
            stop: Notify::new(),
            worked: Notify::new(),
            stopping: AtomicBool::new(false),
            live: Default::default(),
            shells: Default::default(),
            terminals: Default::default(),
            agents_running: Default::default(),
            quiet: Default::default(),
            remotes: Default::default(),
            folder_files: Default::default(),
            folder_paths: Default::default(),
            changing: Default::default(),
            folder_edits: Default::default(),
            looking: Default::default(),
            far: Default::default(),
            copies_read: Default::default(),
            copies_merging: Default::default(),
            links: Default::default(),
            session_files: Default::default(),
            folder_answered: Notify::new(),
            limits_asked: Default::default(),
            models_asked: Default::default(),
            contexts_asked: Default::default(),
            agent_server: None,
            agent_keys: Default::default(),
            window_key: None,
            machine: None,
            apps: Default::default(),
            at_the_door: Default::default(),
            claude_bin: PathBuf::new(),
            codex_bin: None,
            find_agy: Arc::new(|| None),
            codex: Default::default(),
            agy: Default::default(),
            transcripts_dir: PathBuf::new(),
            trash: None,
            data_dir: PathBuf::new(),
            clerse_home: PathBuf::new(),
            tasks: Mutex::new(JoinSet::new()),
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(store: data::store::Store) -> Arc<Self> {
        Arc::new(Self {
            data_dir: std::env::temp_dir(),
            ..Self::idle_for_test(store)
        })
    }

    #[cfg(test)]
    pub(crate) fn idle_for_test(store: data::store::Store) -> Self {
        let numbers = data::store::Numbers::begin(&store).unwrap();
        Self::idle(store, numbers)
    }
}

pub struct Handle {
    app: Arc<App>,
    accept: Vec<tokio::task::JoinHandle<()>>,
    files: Vec<PathBuf>,
    _lock: std::fs::File,
}

impl Handle {
    pub async fn stop_asked(&self) {
        self.app.stop.notified().await;
    }

    pub async fn shutdown(self) {
        for accept in self.accept {
            accept.abort();
            let _ = accept.await;
        }
        let mut tasks = std::mem::take(
            &mut *self
                .app
                .tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        tasks.shutdown().await;
        if let Err(e) = self.app.store.flush_live_text() {
            eprintln!("clerse-daemon: could not save streamed text: {e}");
        }
        if let Err(e) = self.app.numbers().end(&self.app.store) {
            eprintln!("clerse-daemon: clients will read anew, the last number is not kept: {e}");
        }
        for file in &self.files {
            let _ = std::fs::remove_file(file);
        }
    }
}

pub async fn start(config: Config) -> io::Result<Handle> {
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
    let key_file = clerse_protocol::key_path(&config.socket);
    let window_key = clerse_protocol::make_key(&key_file).map_err(|e| lock::named(&key_file, e))?;
    let (store, numbers) = open_numbered(&config)?;
    (store.remember_label(&drivers::claude::LABEL)).map_err(io::Error::other)?;
    let id = store.machine_id().map_err(io::Error::other)?;
    let beside_ours = |ours: &PathBuf| ours.with_file_name(KEEPER);
    let keeper = config.agent_tools.as_ref().map(beside_ours);
    let terminals = features::terminals::Terminals::new(std::path::absolute(&data_dir)?, keeper);
    let agents = config.agent_tools.and_then(|program| {
        communication::agent_socket::open(&program, &config.socket)
            .inspect_err(|e| eprintln!("clerse-daemon: chats cannot start agents: {e}"))
            .ok()
    });
    let (agent_server, agent_listener) = agents.unzip();
    let listener = communication::socket::listen(&config.socket)?;
    let app = Arc::new(App {
        uploads: features::uploads::Uploads::emptied(data_dir.join("uploads")),
        _data_lock: Some(data_lock),
        program: program::Program::this(),
        agent_server,
        window_key: Some(window_key),
        machine: Some(Machine { id }),
        claude_bin: config.claude_bin,
        codex_bin: config.codex_bin,
        find_agy: config.find_agy,
        transcripts_dir: config.transcripts_dir,
        trash: config.trash,
        terminals,
        data_dir,
        clerse_home: config.clerse_home,
        ..App::idle(store, numbers)
    });
    features::folder::resolve_old_answers(&app).map_err(|e| io::Error::other(e.message))?;
    features::transcripts::spawn_hourly_sweep(&app);
    features::links::settle_all_at_start(&app);
    features::canvas_chats::settle_all_at_start(&app).map_err(|e| io::Error::other(e.message))?;
    app.spawn(memory::give_back(app.clone()));
    app.spawn(execution::reply::save_running(app.clone()));
    app.spawn(execution::reply::keep_on_disk(app.clone()));
    app.spawn(execution::inbox::run(app.clone()));
    app.spawn(features::quiet::run(app.clone()));
    app.spawn(features::terminals::watch(app.clone()));
    app.spawn(features::uploads::remove_old(app.clone()));
    app.spawn(features::schedules::run(app.clone(), data::store::now_ms));
    app.worked.notify_one();
    drivers::codex::remove_old_files(&app);
    features::accounts::add_found(&app);
    features::accounts::tell_news(&app);
    use communication::{agent_socket, socket};
    let mut files = vec![config.socket, key_file];
    let mut accept = vec![tokio::spawn(socket::accept_loop(
        app.clone(),
        listener,
        socket::serve,
    ))];
    if let (Some(server), Some(listener)) = (&app.agent_server, agent_listener) {
        files.push(server.socket.clone().into());
        let serve = agent_socket::serve;
        accept.push(tokio::spawn(socket::accept_loop(
            app.clone(),
            listener,
            serve,
        )));
    }
    features::transcripts::sweep(app.clone()).await;
    Ok(Handle {
        app,
        accept,
        files,
        _lock: lock,
    })
}

#[cfg(test)]
fn open_store(config: &Config) -> io::Result<data::store::Store> {
    Ok(open_numbered(config)?.0)
}

fn open_numbered(config: &Config) -> io::Result<(data::store::Store, data::store::Numbers)> {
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
    let now = data::store::now_ms();
    let mut numbers = data::store::Numbers::begin(&store).map_err(failed)?;
    for altered in store.left_over(now).map_err(failed)? {
        numbers.give(&store, Change::Stored(vec![altered]));
    }
    let ended = store.fail_streaming_nodes().map_err(failed)?;
    if ended > 0 {
        eprintln!("clerse-daemon: marked {ended} interrupted turn(s) as error");
    }
    (store.end_agents(None, AgentStatus::Stopped, now)).map_err(failed)?;
    features::shells::settle(&store, now).map_err(failed)?;
    store.remove_quiet_notes().map_err(failed)?;
    store.remove_closed_terminals().map_err(failed)?;
    store.pause_waiting_inboxes().map_err(failed)?;
    store.miss_all_due(now).map_err(failed)?;
    let ended = store.fail_streaming_asides().map_err(failed)?;
    if ended > 0 {
        eprintln!("clerse-daemon: marked {ended} interrupted side question(s) as error");
    }
    Ok((store, numbers))
}

pub(crate) fn create_private_dir(dir: &std::path::Path, mode: u32) -> io::Result<()> {
    if dir.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir).map_err(|e| lock::named(dir, e))?;
    private(dir, mode)
}

pub(crate) fn private(path: &std::path::Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    }
    let _ = (path, mode);
    Ok(())
}

pub async fn run(config: Config) -> io::Result<()> {
    let socket = config.socket.clone();
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let handle = start(config).await?;
    eprintln!("clerse-daemon: listening on {}", socket.display());
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
        _ = handle.stop_asked() => {}
    }
    eprintln!("clerse-daemon: shutting down");
    handle.shutdown().await;
    Ok(())
}

const STORED_ELSEWHERE: [(&str, &str); 16] = [
    ("/chat", "repos"),
    ("/inbox", "waiting"),
    ("/inbox", "asks_about"),
    ("/node", "content"),
    ("/aside", "content"),
    ("/view", "item"),
    ("/view", "calls"),
    ("/view", "plan"),
    ("", "text"),
    ("", "input"),
    ("", "content"),
    ("", "files"),
    ("", "copies"),
    ("", "prompts"),
    ("", "schedules"),
    ("", "tasks"),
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
                has_more: false,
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

    #[test]
    fn the_log_does_not_repeat_the_steps_of_a_plan() {
        let dir = tempfile::tempdir().unwrap();
        let store = data::store::Store::open(&dir.path().join("e.db")).unwrap();
        let app = App::for_test(store);
        let mut events = app.events.subscribe();
        let plan = serde_json::json!({
            "event": "plan_updated",
            "node_id": 7,
            "tasks": [{"id": "1", "subject": "a step", "status": "pending"}],
        });
        app.emit(1, serde_json::from_value::<Event>(plan.clone()).unwrap());
        let (_, told) = events.try_recv().unwrap();
        assert_eq!(serde_json::to_value(&told.event).unwrap(), plan);
        let logged = app.store.logged("plan_updated").unwrap();
        assert_eq!(logged, [r#"{"event":"plan_updated","node_id":7}"#]);
    }

    #[test]
    fn events_are_sent_in_the_order_of_their_numbers_whoever_sends_them() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::for_test(data::store::Store::open(&dir.path().join("e.db")).unwrap());
        let mut events = app.events.subscribe();
        let (senders, each) = (8, EVENTS_KEPT / 8);
        std::thread::scope(|threads| {
            for _ in 0..senders {
                threads.spawn(|| (0..each).for_each(|i| app.emit(1, deleted(i as i64))));
            }
        });
        let told = std::iter::from_fn(|| events.try_recv().ok());
        let told: Vec<_> = told.map(|(_, e)| e.n.expect("it has a number")).collect();
        assert_eq!(told.len(), senders * each);
        let first = told[0];
        assert!(
            told.iter().copied().eq(first..first + told.len() as u64),
            "{told:?}"
        );
    }

    fn deleted(node_id: NodeId) -> Event {
        Event::NodeDeleted { node_id }
    }

    #[test]
    fn what_happens_to_a_terminal_is_told_and_not_logged() {
        let dir = tempfile::tempdir().unwrap();
        let store = data::store::Store::open(&dir.path().join("e.db")).unwrap();
        let app = App::for_test(store);
        let mut events = app.events.subscribe();
        let terminal = serde_json::json!({"id": 3, "project_id": 1, "folder": "/a",
            "shell": "0", "state": "open", "busy": true, "opened_at": 5});
        for (kind, event) in [
            (
                "terminal_updated",
                serde_json::json!({"event": "terminal_updated", "terminal": terminal}),
            ),
            (
                "terminal_closed",
                serde_json::json!({"event": "terminal_closed", "project_id": 1, "terminal_id": 3}),
            ),
        ] {
            let read = serde_json::from_value::<Event>(event.clone());
            assert!(read.is_ok(), "{read:?}");
            app.emit(1, read.unwrap());
            let (_, told) = events.try_recv().unwrap();
            assert_eq!(serde_json::to_value(&told.event).unwrap(), event);
            assert_eq!(app.store.logged(kind).unwrap(), [""; 0]);
        }
    }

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
            let since = events.filter_map(|(_, e)| match e.event {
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

    #[test]
    fn an_event_that_carries_a_node_names_the_agent_of_the_node() {
        use clerse_protocol::{NodeContent, Role};
        let dir = tempfile::tempdir().unwrap();
        let app = App::for_test(data::store::Store::open(&dir.path().join("e.db")).unwrap());
        let project = app.store.add_project("/p", "p").unwrap().id;
        let (role, content) = (Role::Assistant, NodeContent::default());
        let mut node = (app.store)
            .insert_node(project, None, role, NodeStatus::Done, content)
            .unwrap();
        let mut events = app.events.subscribe();
        for agent in [Some(5), None] {
            node.content.agent_id = agent;
            let (created, updated) = (node.clone(), node.clone());
            for event in [
                Event::NodeCreated { node: created },
                Event::NodeUpdated { node: updated },
            ] {
                app.emit(project, event.clone());
                let (to, told) = events.try_recv().unwrap();
                assert_eq!((to, &told.event), (project, &event));
                assert_eq!(told.from_agent, agent, "{event:?}");
            }
        }
    }
}
