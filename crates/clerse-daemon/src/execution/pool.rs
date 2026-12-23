//! Persistent sessions (ADR 0009).
//!
//! A `claude -p --input-format stream-json` process takes a second user message after `result`,
//! so a turn that continues from the node a session last produced can go on in it instead of
//! paying a spawn + `--resume` (recorded: `dev/fixtures/claude/multiturn.ndjson`).
//!
//! Ownership: an [`AnySession`] is owned by exactly one place. While a turn runs in it, the `Turn`
//! owns it (so it is neither idle nor evictable). When the turn ends well a task of the [`Pool`]
//! gets it ([`watch`]), under the assistant node it produced (its "tip"); the next turn from that
//! node asks the task for it back. That task goes on reading: a CLI can say things while idle, or
//! end, or start a turn of its own. Dropping a session kills its process (Claude: the whole
//! group), so eviction, idle timeout and daemon shutdown all just drop it.
//!
//! A process that runs something in the background ([`Running::busy`], the one place that says so) is
//! not idle, though no turn runs in it: it is neither evicted nor counted, its idle time starts when
//! the last of it ends, and only its own end, "Stop" on a shell or the daemon's end stops that.
//!
//! How many stay is a question of memory, not of number: [`keep`] looks at what the idle ones use when
//! one is parked and every [`LOOK_SECS`], and ends those unused longest until the rest fits.

use crate::App;
use crate::control::paths;
use crate::control::permissions::{self, Asks};
use crate::drivers::event::{DriverEvent, Woke};
use crate::drivers::{self, AnySession, Purpose, Question, Setup, Stop, Users, process};
use crate::execution::reply;
use crate::execution::start::{NoPlace, own_place, start_own_turn};
use crate::execution::turn::add_own_turn;
use crate::features::accounts::Cli;
use crate::features::agents::TurnAgents;
use crate::features::shells::{Busy, Running};
use crate::features::{commands, mode, usage};
use clerse_protocol::{AgentStatus, NodeId, PermissionMode, ProjectId};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{Notify, mpsc, oneshot};

/// `global/live_memory_mb`: what all idle processes together may use; 0 keeps none.
const DEFAULT_MEMORY_MB: u64 = 4096;
pub(crate) const MAX_MEMORY_MB: u64 = 1024 * 1024;
/// `global/live_idle_secs`: an idle process is killed after this (1-86400, default 1 hour).
const DEFAULT_IDLE_SECS: u64 = 3600;
/// How often the memory of the idle ones is looked at: it can grow without a turn.
const LOOK_SECS: u64 = 60;
/// How long a turn of the CLI's own waits for the turn that runs in its window to take its session.
const TAKE_WAIT: Duration = Duration::from_secs(1);

/// A session and all that goes on in its process beside a turn. In this order: the process dies
/// before anything of it is said to be over.
pub(crate) struct Live {
    pub session: AnySession,
    pub running: Running,
    pub agents: TurnAgents,
    pub asks: Asks,
    /// A turn the CLI started by itself runs in it, and has no reply yet.
    pub woken: Option<Woke>,
}

/// A parked session, as its [`watch`] task knows it.
struct Idle {
    id: u64,
    tip: NodeId,
    /// What its last turn ran with.
    setup: Setup,
    /// Its process; sessions can share one.
    pid: Option<u32>,
    /// The sessions of that process, those with a turn too.
    users: Option<Users>,
    busy: Busy,
    /// An agent works in it that only its driver knows of.
    agents: Arc<AtomicBool>,
    /// No turn goes on in it: it ends once nothing runs in it any more.
    retired: bool,
    /// Asks the task for the session. Dropped unasked, the session is dropped too.
    give_back: oneshot::Sender<oneshot::Sender<Live>>,
    /// For the session ([`Pool::ask`]).
    questions: mpsc::UnboundedSender<Question>,
}

impl Idle {
    /// Nothing runs in it.
    fn rests(&self) -> bool {
        !self.busy.is() && !self.agents.load(Ordering::Relaxed)
    }
}

/// What processes use, in bytes; one that cannot be read is missing.
type Memory = Arc<dyn Fn(&[u32]) -> HashMap<u32, u64> + Send + Sync>;

pub(crate) struct Pool {
    /// Least recently used first.
    idle: Mutex<Vec<Idle>>,
    /// [`keep`] runs. Changed only with `idle` locked.
    kept: AtomicBool,
    /// Asks [`keep`] to look now.
    look: Notify,
    /// How long one may be idle, as [`Pool::trim`] last read it.
    idle_for: tokio::sync::watch::Sender<Duration>,
    memory: Memory,
    next_id: AtomicU64,
    /// Tips whose turn has its result but still holds the session (waiting for the context
    /// answer, up to 3 s). A turn from such a tip waits for it instead of forking.
    settling: Mutex<HashSet<NodeId>>,
    changed: Notify,
}

impl Default for Pool {
    fn default() -> Self {
        Self {
            idle: Default::default(),
            kept: Default::default(),
            look: Default::default(),
            idle_for: tokio::sync::watch::Sender::new(Duration::from_secs(DEFAULT_IDLE_SECS)),
            memory: Arc::new(process::memory),
            next_id: Default::default(),
            settling: Default::default(),
            changed: Default::default(),
        }
    }
}

/// Marks `tip` as settling until dropped (after the process was parked or killed).
pub(crate) struct Settling(Arc<App>, NodeId);
impl Drop for Settling {
    fn drop(&mut self) {
        self.0
            .live
            .settling
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.1);
        self.0.live.changed.notify_waiters();
    }
}

impl Pool {
    pub(crate) fn settling(app: &Arc<App>, tip: NodeId) -> Settling {
        app.live
            .settling
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(tip);
        Settling(app.clone(), tip)
    }

    fn idle(&self) -> MutexGuard<'_, Vec<Idle>> {
        self.idle.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// [`Self::take`] for a turn in `window`, first waiting for one that is just finishing with that
    /// session. Another window than `tip`'s gets no process in which something runs: a Stop or a
    /// failure there could end it, and it belongs to the window that started it.
    pub(crate) async fn take_wait(
        app: &App,
        tip: NodeId,
        window: Option<NodeId>,
        wanted: &Setup,
    ) -> Option<Live> {
        let pool = &app.live;
        let of_tip = mode::window_head(&app.store, tip).ok();
        let own = of_tip.is_some() && of_tip == window;
        loop {
            let changed = pool.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable(); // before the checks: a change in between must wake us
            // Asked before the pool is: a turn parks its session first and then stops settling.
            let settling = pool
                .settling
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&tip);
            if let Some(w) = Self::take(app, tip, own, wanted).await {
                return Some(w);
            }
            if !settling {
                return None;
            }
            changed.await;
        }
    }

    /// The idle session that last produced `tip`, if it can run a turn as `wanted` and still lives; if
    /// something runs in it, only for the window that is its `own`.
    async fn take(app: &App, tip: NodeId, own: bool, wanted: &Setup) -> Option<Live> {
        /// Given up on (a Stop) with the session already on its way, it is over like any other.
        struct Coming<'a>(&'a App, oneshot::Receiver<Live>);
        impl Drop for Coming<'_> {
            fn drop(&mut self) {
                self.1.close();
                if let Ok(mut live) = self.1.try_recv() {
                    drop(live.session);
                    live.agents.settle(self.0, AgentStatus::Stopped);
                }
            }
        }
        let entry = {
            let mut idle = app.live.idle();
            let i = idle.iter().position(|p| {
                // Asked with the lock that hands it out held: it can have been parked just now.
                let may = own || p.rests();
                p.tip == tip && may && !p.retired && drivers::fits(&p.setup, wanted)
            })?;
            idle.remove(i)
        };
        let (tx, rx) = oneshot::channel();
        let mut coming = Coming(app, rx);
        entry.give_back.send(tx).ok()?;
        (&mut coming.1).await.ok() // Err: it ended just now
    }

    /// Puts `question` to an idle session of `cli`: to the one that produced `tip` if that is given,
    /// else to the last used one. False: there is none. The session stays where it is, no younger
    /// than before; if it goes meanwhile, the question is dropped.
    pub(crate) fn ask(&self, cli: &Cli, tip: Option<NodeId>, question: Question) -> bool {
        let idle = self.idle();
        let one =
            (idle.iter().rev()).find(|p| p.setup.cli == *cli && tip.is_none_or(|tip| tip == p.tip));
        one.is_some_and(|p| p.questions.send(question).is_ok())
    }

    /// Whether the turn of `tip` is over and its process still being asked about the context.
    pub(crate) fn is_settling(&self, tip: NodeId) -> bool {
        (self.settling.lock().unwrap_or_else(|e| e.into_inner())).contains(&tip)
    }

    /// Waits for the turns that are just finishing with their sessions: those are idle then.
    pub(crate) async fn settled(&self) {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable(); // before the check, as in `take_wait`
            let none = (self.settling.lock().unwrap_or_else(|e| e.into_inner())).is_empty();
            if none {
                return;
            }
            changed.await;
        }
    }

    /// Something became idle, or a setting changed. With no budget all idle ones end here; else
    /// [`keep`] looks what they use. Another time limit counts for those that are idle already.
    pub(crate) fn trim(&self, app: &App) {
        self.idle_for.send_if_modified(|now| {
            let set = idle_for(app);
            std::mem::replace(now, set) != set
        });
        if budget(app) == 0 {
            let evicted = over(&mut self.idle(), 0, &HashMap::new());
            drop(evicted);
        }
        self.look.notify_one();
    }

    /// Nothing runs in session `id` any more: it was used until now.
    fn used_until_now(&self, id: u64) {
        let mut idle = self.idle();
        if let Some(i) = idle.iter().position(|p| p.id == id) {
            let entry = idle.remove(i);
            idle.push(entry);
        }
    }

    /// `(entry_id, tip, purpose)` of every session idle now, so a caller can decide which to evict
    /// without holding the pool lock across store reads.
    pub(crate) fn list(&self) -> Vec<(u64, NodeId, Purpose)> {
        self.idle()
            .iter()
            .map(|p| (p.id, p.tip, p.setup.purpose.clone()))
            .collect()
    }

    /// End session `id` if it is still here: at once, or when nothing runs in it any more.
    pub(crate) fn expire(&self, id: u64) {
        let gone = {
            let mut idle = self.idle();
            let at = idle.iter().position(|p| p.id == id);
            match at {
                Some(i) if !idle[i].rests() => {
                    idle[i].retired = true;
                    None
                }
                Some(i) => Some(idle.remove(i)),
                None => None,
            }
        };
        drop(gone);
    }

    /// Session `id` is over, or runs a turn. False: it was not here any more.
    fn remove(&self, id: u64) -> bool {
        let mut idle = self.idle();
        let was = idle.len();
        idle.retain(|p| p.id != id);
        idle.len() < was
    }

    fn is_retired(&self, id: u64) -> bool {
        self.idle().iter().any(|p| p.id == id && p.retired)
    }

    /// Something runs in the background of a process without a turn.
    #[cfg(test)]
    fn any_busy(&self) -> bool {
        self.idle().iter().any(|p| p.busy.is())
    }
}

/// A process with nothing but idle sessions.
struct IdleProcess {
    pid: Option<u32>,
    sessions: Vec<u64>,
}

/// Longest unused first; one with several sessions was used when the last of them was.
fn idle_processes(idle: &[Idle]) -> Vec<IdleProcess> {
    let mut all: Vec<IdleProcess> = vec![];
    for p in idle.iter().rev() {
        match all.iter_mut().find(|a| a.pid.is_some() && a.pid == p.pid) {
            Some(same) => same.sessions.push(p.id),
            None => all.push(IdleProcess {
                pid: p.pid,
                sessions: vec![p.id],
            }),
        }
    }
    all.retain(|a| {
        let mut parked = idle.iter().filter(|p| a.sessions.contains(&p.id));
        // A session of it that is not parked has a turn, or is a side question.
        let all_parked = |u: &Users| u.sessions(a.sessions.len()) <= a.sessions.len();
        parked.all(|p| p.rests() && p.users.as_ref().is_none_or(all_parked))
    });
    all.reverse();
    all
}

/// Takes the processes unused longest out, with all their sessions, until those left use at most
/// `budget`. One of unknown size frees nothing that is known, so it stays, except when none may.
fn over(idle: &mut Vec<Idle>, budget: u64, used: &HashMap<u32, u64>) -> Vec<Idle> {
    let of = |p: &IdleProcess| p.pid.and_then(|pid| used.get(&pid)).copied().unwrap_or(0);
    let processes = idle_processes(idle);
    let mut sum: u64 = processes.iter().map(of).sum();
    let mut cut = vec![];
    for p in &processes {
        if budget > 0 && (sum <= budget || of(p) == 0) {
            continue;
        }
        sum -= of(p);
        cut.extend(idle.extract_if(.., |i| p.sessions.contains(&i.id)));
    }
    cut
}

/// Ends idle processes until the others fit the budget, for as long as any session is parked.
async fn keep(app: Arc<App>) {
    let mut unread = HashSet::new();
    loop {
        // Read before the pool is locked: its lock and the store's are never nested.
        let budget = budget(&app);
        let pids: Vec<_> = (idle_processes(&app.live.idle()).iter())
            .filter_map(|p| p.pid)
            .collect();
        let mut used = HashMap::new();
        if budget > 0 && !pids.is_empty() {
            let (memory, asked) = (app.live.memory.clone(), pids.clone());
            let read = tokio::task::spawn_blocking(move || memory(&asked)).await;
            used = read.unwrap_or_default();
            for pid in pids {
                if !used.contains_key(&pid) && unread.insert(pid) {
                    eprintln!("clerse-daemon: the memory of idle process {pid} is not known");
                }
            }
        }
        // Meanwhile some may have been taken for a turn, or ended: only what is idle now is counted.
        let evicted = over(&mut app.live.idle(), budget, &used);
        drop(evicted);
        {
            let idle = app.live.idle();
            if idle.is_empty() {
                app.live.kept.store(false, Ordering::Relaxed);
                return;
            }
        }
        let wait = Duration::from_secs(LOOK_SECS);
        let _ = tokio::time::timeout(wait, app.live.look.notified()).await;
    }
}

fn setting_u64(app: &App, key: &str) -> Option<u64> {
    app.store
        .get_setting("global", key)
        .ok()
        .flatten()?
        .as_u64()
}

/// In bytes.
fn budget(app: &App) -> u64 {
    setting_u64(app, "live_memory_mb")
        .unwrap_or(DEFAULT_MEMORY_MB)
        .min(MAX_MEMORY_MB)
        * 1024
        * 1024
}

fn idle_for(app: &App) -> Duration {
    Duration::from_secs(
        setting_u64(app, "live_idle_secs").map_or(DEFAULT_IDLE_SECS, |n| n.clamp(1, 86_400)),
    )
}

/// Whose session is parked: where what it says while idle belongs.
pub(crate) struct Parked {
    pub tip: NodeId,
    pub project_id: ProjectId,
    /// Root of the tip's chat.
    pub chat_root: NodeId,
    pub setup: Setup,
}

impl Parked {
    /// The mode its process runs in.
    pub(crate) fn mode(&self) -> PermissionMode {
        match self.setup.purpose {
            Purpose::Chat { mode } => mode,
            Purpose::Aside | Purpose::Describe | Purpose::Question => Default::default(),
        }
    }
}

/// Keep a finished turn's session for the next turn from its node, as far as the budget allows.
/// Returns its id here.
pub(crate) fn park(app: &Arc<App>, whose: Parked, live: Live) -> u64 {
    let id = app.live.next_id.fetch_add(1, Ordering::Relaxed);
    let (give_back, asked) = oneshot::channel();
    let (questions, to_ask) = mpsc::unbounded_channel();
    let agents = Arc::new(AtomicBool::new(live.session.agents_open()));
    {
        let mut idle = app.live.idle();
        idle.push(Idle {
            id,
            tip: whose.tip,
            setup: whose.setup.clone(),
            pid: live.session.pid(),
            users: live.session.users(),
            busy: live.running.busy().clone(),
            agents: agents.clone(),
            retired: false,
            give_back,
            questions,
        });
        // Under the lock: a session that ends at once has to find its entry, to remove it.
        app.spawn(watch(
            app.clone(),
            id,
            whose,
            live,
            (asked, to_ask),
            agents,
            app.live.idle_for.subscribe(),
        ));
        if !app.live.kept.swap(true, Ordering::Relaxed) {
            app.spawn(keep(app.clone()));
        }
    }
    app.live.trim(app);
    id
}

/// Gives a parked session to the turn that asked for it.
fn give(app: &Arc<App>, whose: Parked, live: Live, back: oneshot::Sender<Live>) {
    if let Err(live) = back.send(live) {
        // The turn that asked was stopped meanwhile: it stays for the next one.
        park(app, whose, live);
    }
}

/// Owns a parked session until it is asked for, evicted, idle for longer than `limit`, or over. What its agents
/// do meanwhile goes into their own chats; they are over with it. A turn the CLI starts by itself, and
/// that must not be interrupted, becomes a reply of its own.
async fn watch(
    app: Arc<App>,
    id: u64,
    whose: Parked,
    mut live: Live,
    (mut asked, mut to_ask): (
        oneshot::Receiver<oneshot::Sender<Live>>,
        mpsc::UnboundedReceiver<Question>,
    ),
    has_agents: Arc<AtomicBool>,
    mut limit: tokio::sync::watch::Receiver<Duration>,
) {
    let mut idle_since = tokio::time::Instant::now();
    let timer = tokio::time::sleep(*limit.borrow());
    tokio::pin!(timer);
    let busy = live.running.busy().clone();
    // Its window's turn had its time to take the session.
    let mut apart = false;
    // A turn of the CLI's own was interrupted here: when it must have ended.
    let mut ends_by = None;
    let mut worked = false;
    loop {
        has_agents.store(live.session.agents_open(), Ordering::Relaxed);
        let works = busy.is() || has_agents.load(Ordering::Relaxed);
        if worked && !works {
            if app.live.is_retired(id) {
                break;
            }
            // Idle from now on.
            idle_since = tokio::time::Instant::now();
            timer.as_mut().reset(idle_since + *limit.borrow());
            app.live.used_until_now(id);
            app.live.trim(&app);
        }
        worked = works;
        if let Some(woke) = live.woken.take() {
            match own_place(&app, &whose, apart) {
                // No longer here: somebody asked for it.
                Ok(place) if app.live.remove(id) => {
                    let Err((e, back)) = start_own_turn(&app, whose, place, &woke, live) else {
                        return;
                    };
                    eprintln!(
                        "clerse-daemon: a turn of the CLI's own is lost: {}",
                        e.message
                    );
                    live = *back;
                    break;
                }
                Ok(_) | Err(NoPlace::Busy) => {
                    // Not read meanwhile: what the CLI says is for who gets the session.
                    match tokio::time::timeout(TAKE_WAIT, &mut asked).await {
                        Ok(Ok(back)) => return give(&app, whose, live, back),
                        Ok(Err(_)) => break,
                        Err(_) => (live.woken, apart) = (Some(woke), true),
                    }
                    continue;
                }
                Err(NoPlace::Never) => match live.session.interrupt() {
                    Stop::Asked(limit) => ends_by = Some(tokio::time::Instant::now() + limit),
                    Stop::MustKill => break,
                },
            }
        }
        let Live {
            session,
            running,
            agents,
            asks,
            woken,
        } = &mut live;
        tokio::select! {
            biased;
            back = &mut asked => {
                // Err: evicted, so the session ends here.
                let Ok(back) = back else { break };
                return give(&app, whose, live, back);
            }
            _ = tokio::time::sleep_until(ends_by.unwrap_or_else(tokio::time::Instant::now)),
                if ends_by.is_some() => break,
            Ok(()) = limit.changed() => {
                timer.as_mut().reset(idle_since + *limit.borrow_and_update());
            }
            _ = &mut timer, if !works => break,
            Some(question) = to_ask.recv() => session.ask(question),
            Some(task) = running.stop_asked() => session.stop_task(&task),
            // Before the CLI, as in a turn.
            Some(decided) = asks.decided() => {
                if let Some(update) = decided.update {
                    agents.answer_tool(&app, &update);
                }
                if let Some(verdict) = decided.verdict {
                    session.answer(verdict);
                }
            }
            said = session.next() => match said {
                Ok(DriverEvent::SelfTurn) => {
                    self_turn(session);
                    break;
                }
                Ok(DriverEvent::OwnTurn { cost }) => add_own_turn(&app, whose.tip, cost),
                Ok(DriverEvent::Woken(woke)) => *woken = Some(woke),
                Ok(DriverEvent::TurnEnd(turn)) => {
                    // The one interrupted here.
                    ends_by = None;
                    add_own_turn(&app, whose.tip, turn.cost_turn);
                }
                Ok(DriverEvent::Background(line)) => {
                    running.on_line(line, whose.tip, agents.tools(), false);
                }
                Ok(DriverEvent::Agent(line)) => {
                    agents.on_event(&app, line, &whose.setup.cwd, None);
                }
                // Of the turn that was interrupted: the CLI takes it back.
                Ok(DriverEvent::Ask(ask)) if ends_by.is_some() && ask.agent.is_none() => {}
                // Only an agent asks now. The request is of the last reply's window.
                Ok(DriverEvent::Ask(mut ask)) => {
                    paths::look(&mut ask, &whose.setup.cwd).await;
                    if let Some(tool) = &ask.tool_id {
                        agents.ask_tool(&app, tool);
                    }
                    let agent = agents.asking(ask.tool_id.as_deref(), ask.agent.as_deref());
                    let driver = whose.setup.cli.driver;
                    let ask = permissions::Ask {
                        outlives: true,
                        ..permissions::Ask::new(ask, driver, whose.mode(), agent)
                    };
                    asks.ask(whose.project_id, whose.tip, ask);
                }
                Ok(DriverEvent::AskGone(ask)) => permissions::withdraw(&app, ask),
                Ok(DriverEvent::YesNotSaid { ask, told_no, why }) => {
                    if let Some((node, update)) = asks.yes_not_said(ask, told_no, &why)
                        && !agents.answer_tool(&app, &update)
                    {
                        reply::answer_late(&app, node, &update);
                    }
                }
                Ok(DriverEvent::Limits(windows)) => {
                    usage::record(&app, &whose.setup.cli, windows);
                }
                Ok(DriverEvent::Commands(line)) => {
                    let list = commands::Whose {
                        chat_root: whose.chat_root,
                        account: whose.setup.cli.account,
                    };
                    commands::record(&app, whose.project_id, list, &line);
                }
                Ok(_) => {} // about a turn that is over
                Err(_) => break,
            }
        }
    }
    drop(live.session);
    live.agents.settle(&app, AgentStatus::Stopped);
    app.live.remove(id);
}

/// What happens when a CLI starts a turn nobody sent for and its driver could not hold it
/// ([`DriverEvent::OwnTurn`] says that one did). Decided here and nowhere else: the session ends, so
/// that it cannot go on unseen; the next message forks.
pub(crate) fn self_turn(session: &mut AnySession) {
    eprintln!(
        "clerse-daemon: process {:?} started a turn on its own; killed",
        session.pid()
    );
    session.kill();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use crate::drivers::event::{Ask, AskId, BackgroundLine, End, TurnEnd};
    use crate::drivers::script::{self, Script};
    use crate::features::accounts::Cli;
    use clerse_protocol::{
        Allow, NodeStatus, PermissionMode, Role, ShellStatus, ToolKind, UsageWindow,
    };
    use serde_json::Value;

    fn setup(mode: PermissionMode) -> Setup {
        Setup {
            cli: Cli {
                account: 1,
                driver: Default::default(),
                bin: "claude".into(),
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

    fn app(settings: &[(&str, u64)]) -> (tempfile::TempDir, Arc<App>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("pool.db")).unwrap();
        for (key, n) in settings {
            store.set_setting("global", key, &(*n).into()).unwrap();
        }
        let mut app = App::for_test(store);
        // The made-up ids of these tests can be those of real processes.
        Arc::get_mut(&mut app).unwrap().live.memory = Arc::new(|_| HashMap::new());
        (dir, app)
    }

    const GB: u64 = 1 << 30;

    /// What the test says each process uses.
    type Sizes = Arc<Mutex<HashMap<u32, u64>>>;

    fn sized(
        settings: &[(&str, u64)],
        sizes: &[(u32, u64)],
    ) -> (tempfile::TempDir, Arc<App>, Sizes) {
        let (dir, mut app) = app(settings);
        let sizes: Sizes = Arc::new(Mutex::new(sizes.iter().copied().collect()));
        let read = sizes.clone();
        Arc::get_mut(&mut app).unwrap().live.memory = Arc::new(move |pids| {
            let all = read.lock().unwrap();
            let one = |p: &u32| Some((*p, *all.get(p)?));
            pids.iter().filter_map(one).collect()
        });
        (dir, app, sizes)
    }

    /// Longer than between two looks.
    async fn a_look_later() {
        tokio::time::sleep(Duration::from_secs(LOOK_SECS + 1)).await;
    }

    fn live(app: &Arc<App>, session: script::ScriptSession) -> Live {
        Live {
            session: AnySession::Script(session),
            running: Running::new(app, 1),
            agents: TurnAgents::new(1, 1),
            asks: Asks::new(app),
            woken: None,
        }
    }

    /// A session of process `pid`, parked under `tip`.
    fn parked(app: &Arc<App>, tip: NodeId, pid: u32) -> Script {
        let (session, script) = script::session(pid);
        let whose = Parked {
            tip,
            project_id: 1,
            chat_root: 1,
            setup: setup(PermissionMode::Auto),
        };
        park(app, whose, live(app, session));
        script
    }

    /// A stored chat: its message and the reply.
    fn chat(app: &App) -> (NodeId, NodeId) {
        let project = app.store.add_project("/p", "p").unwrap().id;
        let node = |parent, role| {
            let done = NodeStatus::Done;
            let node = (app.store).insert_node(project, parent, role, done, Default::default());
            node.unwrap().id
        };
        let message = node(None, Role::User);
        (message, node(Some(message), Role::Assistant))
    }

    fn tips(app: &App) -> Vec<NodeId> {
        app.live.list().into_iter().map(|(_, tip, _)| tip).collect()
    }

    /// Lets the pool's tasks do what they have to.
    async fn until(what: impl Fn() -> bool) {
        let done = async {
            while !what() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        (tokio::time::timeout(Duration::from_secs(5), done).await).expect("within 5 s");
    }

    #[tokio::test]
    async fn a_parked_session_comes_back_only_for_its_node_and_a_setup_that_fits() {
        let (_dir, app) = app(&[]);
        let script = parked(&app, 7, 1);
        let auto = setup(PermissionMode::Auto);
        assert!(Pool::take(&app, 8, true, &auto).await.is_none());
        let bypass = setup(PermissionMode::Bypass);
        assert!(Pool::take(&app, 7, true, &bypass).await.is_none());
        assert_eq!(tips(&app), [7], "asking for something else leaves it there");

        let live = Pool::take(&app, 7, true, &auto).await.expect("it is there");
        assert!(tips(&app).is_empty() && script.open());
        assert!(
            Pool::take(&app, 7, true, &auto).await.is_none(),
            "only once"
        );
        drop(live);
        assert!(!script.open());
    }

    /// The turn that asked was stopped just when the session was on its way to it.
    #[tokio::test]
    async fn a_session_nobody_receives_is_over_with_its_agents() {
        let (_dir, app) = app(&[]);
        let project = app.store.add_project("/p", "p").unwrap().id;
        let reply = (app.store)
            .insert_node(
                project,
                None,
                clerse_protocol::Role::Assistant,
                clerse_protocol::NodeStatus::Done,
                Default::default(),
            )
            .unwrap()
            .id;
        let (session, script) = script::session(1);
        let mut live = live(&app, session);
        live.agents = TurnAgents::new(project, reply);
        let agent = live.agents.on_spawn("a", &serde_json::json!({}), 1);
        live.agents.publish(&app, agent);
        assert_eq!(app.work().agents, 1);
        let auto = setup(PermissionMode::Auto);
        let whose = Parked {
            tip: reply,
            project_id: project,
            chat_root: reply,
            setup: auto.clone(),
        };
        park(&app, whose, live);
        {
            let mut asked = std::pin::pin!(Pool::take(&app, reply, true, &auto));
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(asked.as_mut().poll(&mut cx).is_pending());
            // One task: the pool's runs only while this one waits, and then hands it over.
            for _ in 0..10 {
                tokio::task::yield_now().await;
            }
            assert!(script.open(), "it is on its way");
            assert_eq!(app.work().agents, 1);
        }
        assert!(!script.open());
        assert!(!app.work().any());
        let agents = app.store.agents(reply).unwrap();
        assert_eq!(agents[0].status, AgentStatus::Stopped);
    }

    #[tokio::test]
    async fn a_parked_session_that_ends_or_starts_a_turn_leaves_the_pool() {
        let (_dir, app) = app(&[]);
        let (over, wakes, stays) = (parked(&app, 1, 1), parked(&app, 2, 2), parked(&app, 3, 3));
        let Script { says, .. } = over;
        drop(says);
        wakes.says.send(DriverEvent::SelfTurn).unwrap();
        until(|| tips(&app) == [3]).await;
        assert!(!wakes.open(), "its process must not go on");
        assert!(stays.open());
    }

    fn limits() -> DriverEvent {
        DriverEvent::Limits(vec![UsageWindow {
            id: "five_hour".into(),
            label: "5 hours".into(),
            group: None,
            used: 0.12,
            resets_at: None,
        }])
    }

    #[tokio::test]
    async fn what_a_parked_session_says_about_its_account_is_kept() {
        let (_dir, app) = app(&[]);
        let script = parked(&app, 1, 1);
        script.says.send(limits()).unwrap();
        until(|| !app.store.usage_limits().unwrap().is_empty()).await;
        assert_eq!(tips(&app), [1], "that is not a turn");
    }

    #[tokio::test]
    async fn the_limits_of_a_login_the_account_no_longer_has_are_not_kept() {
        let (_dir, app) = app(&[]);
        let script = parked(&app, 1, 1);
        let mut account = app.store.account(1).unwrap().unwrap();
        account.config_dir = Some("/x/other".into());
        app.store.save_account(&account).unwrap();
        script.says.send(limits()).unwrap();
        script.says.send(DriverEvent::SelfTurn).unwrap(); // both were read once this ends it
        until(|| tips(&app).is_empty()).await;
        assert_eq!(app.store.usage_limits().unwrap(), []);
    }

    #[tokio::test(start_paused = true)]
    async fn over_the_budget_the_longest_unused_ends_not_the_biggest() {
        let (_dir, app, _) = sized(&[], &[(10, GB), (20, 3 * GB), (30, GB / 2), (40, GB / 2)]);
        let first = parked(&app, 1, 10);
        let rest = [
            parked(&app, 2, 20),
            parked(&app, 3, 30),
            parked(&app, 4, 40),
        ];
        until(|| !first.open()).await;
        a_look_later().await;
        assert_eq!(tips(&app), [2, 3, 4], "4 GB fit");
        assert!(rest.iter().all(Script::open));
    }

    #[tokio::test(start_paused = true)]
    async fn any_number_of_small_ones_stays() {
        let sizes: Vec<_> = (1..=30).map(|pid| (pid, GB / 10)).collect();
        let (_dir, app, _) = sized(&[], &sizes);
        let all: Vec<_> = (1..=30).map(|n| parked(&app, n, n as u32)).collect();
        a_look_later().await;
        assert!(all.iter().all(Script::open));
    }

    #[tokio::test(start_paused = true)]
    async fn sessions_of_one_process_count_once_and_end_together() {
        let (_dir, app, sizes) = sized(&[], &[(10, 3 * GB), (20, GB)]);
        let old = parked(&app, 1, 10);
        let other = parked(&app, 2, 20);
        let new = parked(&app, 3, 10); // so process 10 was used last
        a_look_later().await;
        assert_eq!(tips(&app), [1, 2, 3], "4 GB, not 7");

        sizes.lock().unwrap().insert(20, 2 * GB);
        a_look_later().await;
        assert_eq!(tips(&app), [1, 3], "it grew, and was unused longest");
        assert!(!other.open());

        sizes.lock().unwrap().insert(10, 5 * GB);
        a_look_later().await;
        assert!(tips(&app).is_empty() && !old.open() && !new.open());
    }

    #[tokio::test(start_paused = true)]
    async fn a_process_with_a_turn_in_another_session_is_not_idle() {
        let (_dir, app, _) = sized(&[], &[(10, 5 * GB)]);
        let process = Users::default();
        let in_process = |tip| {
            let (mut session, script) = script::session(10);
            session.users = Some(process.clone());
            let whose = Parked {
                tip,
                project_id: 1,
                chat_root: 1,
                setup: setup(PermissionMode::Auto),
            };
            (whose, live(&app, session), script)
        };
        let (whose, session, parked) = in_process(1);
        let (turn, running, _script) = in_process(2);
        park(&app, whose, session);
        app.store
            .set_setting("global", "live_memory_mb", &0.into())
            .unwrap();
        app.live.trim(&app);
        a_look_later().await;
        assert!(parked.open(), "ending it would free nothing");
        park(&app, turn, running);
        until(|| tips(&app).is_empty() && !parked.open()).await;
    }

    #[tokio::test(start_paused = true)]
    async fn one_of_unknown_size_ends_nothing() {
        let (_dir, app, sizes) = sized(&[], &[(20, 3 * GB)]);
        let unknown = parked(&app, 1, 10);
        let known = parked(&app, 2, 20);
        a_look_later().await;
        assert!(unknown.open() && known.open());
        sizes.lock().unwrap().insert(20, 5 * GB);
        a_look_later().await;
        assert!(unknown.open() && !known.open());
    }

    #[tokio::test(start_paused = true)]
    async fn a_budget_of_nothing_keeps_none() {
        let (_dir, app) = app(&[]);
        let before = parked(&app, 1, 10);
        a_look_later().await;
        assert!(before.open());
        app.store
            .set_setting("global", "live_memory_mb", &0.into())
            .unwrap();
        app.live.trim(&app);
        assert!(tips(&app).is_empty(), "at once");
        parked(&app, 2, 20);
        assert!(tips(&app).is_empty());
        until(|| !before.open()).await;
        until(|| !app.live.kept.load(Ordering::Relaxed)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_idle_session_ends_after_an_hour() {
        let (_dir, app) = app(&[]);
        let script = parked(&app, 1, 1);
        tokio::time::sleep(Duration::from_secs(3590)).await;
        assert!(script.open());
        tokio::time::sleep(Duration::from_secs(20)).await;
        assert!(!script.open() && tips(&app).is_empty());
    }

    #[tokio::test]
    async fn an_idle_session_ends_after_its_time() {
        let (_dir, app) = app(&[("live_idle_secs", 1)]);
        let script = parked(&app, 1, 1);
        until(|| !script.open()).await;
        until(|| tips(&app).is_empty()).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_shorter_idle_time_counts_for_a_session_that_is_parked_already() {
        let (_dir, app) = app(&[]);
        let script = parked(&app, 1, 1);
        a_look_later().await;
        let secs = 60u64.into();
        app.store
            .set_setting("global", "live_idle_secs", &secs)
            .unwrap();
        app.live.trim(&app);
        tokio::time::sleep(Duration::from_secs(600)).await;
        assert!(!script.open(), "unused for ten minutes, one is allowed");
    }

    #[tokio::test]
    async fn a_turn_waits_for_the_session_of_one_that_settles() {
        let (_dir, app) = app(&[]);
        let auto = setup(PermissionMode::Auto);
        let settling = Pool::settling(&app, 5);
        let waits = {
            let (app, auto) = (app.clone(), auto.clone());
            tokio::spawn(async move { Pool::take_wait(&app, 5, Some(1), &auto).await.is_some() })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waits.is_finished());
        let _script = parked(&app, 5, 1);
        drop(settling);
        assert!(waits.await.unwrap(), "it goes on in that session");

        // One that settles without parking (it was killed) is not waited for any longer.
        let settling = Pool::settling(&app, 6);
        let waits = {
            let app = app.clone();
            tokio::spawn(async move { Pool::take_wait(&app, 6, Some(1), &auto).await.is_none() })
        };
        drop(settling);
        assert!(waits.await.unwrap());
    }

    /// The user changed the model meanwhile, so the window's turn runs in another process.
    #[tokio::test]
    async fn deny_and_stop_tells_an_idle_session_no_and_stops_no_turn_of_another() {
        let (_dir, app) = app(&[]);
        let stop = serde_json::json!("stop");
        (app.store)
            .set_setting("global", permissions::ON_TIMEOUT_KEY, &stop)
            .unwrap();
        let (chat, tip) = chat(&app);
        let mut script = parked(&app, tip, 1);
        script.says.send(started("a")).unwrap();
        let ask = Ask {
            id: AskId::next(),
            tool_id: None,
            agent: Some("a".into()),
            tool: "Bash".into(),
            kind: ToolKind::Command,
            input: serde_json::json!({"command": "ls"}),
            files: vec![],
            moves_to: vec![],
            details: vec![],
            description: None,
            reason: None,
            allow: Allow::Always,
        };
        script.says.send(DriverEvent::Ask(ask)).unwrap();
        until(|| !app.perms.pending().is_empty()).await;
        let slot = app.claim_turn(Some(chat), 1).unwrap();
        permissions::on_timeout_expired(&app, &app.perms.pending()[0].request_id);
        until(|| !script.stdin.is_empty()).await;
        assert_eq!(script.stdin.try_recv().unwrap(), "Deny(TimedOut)");
        let stopped = tokio::time::timeout(Duration::from_millis(20), slot.cancel.notified()).await;
        assert!(stopped.is_err());
    }

    #[tokio::test]
    async fn a_process_that_runs_something_is_given_to_its_own_window_only() {
        let (_dir, app) = app(&[]);
        let (chat, tip) = chat(&app);
        let branch = chat + 100;
        let auto = setup(PermissionMode::Auto);
        let script = parked(&app, tip, 1);
        script.says.send(started("a")).unwrap();
        until(|| app.live.any_busy()).await;
        assert!((Pool::take_wait(&app, tip, Some(branch), &auto).await).is_none());
        assert!(script.open() && tips(&app) == [tip]);
        assert!((Pool::take_wait(&app, tip, Some(chat), &auto).await).is_some());

        let _idle = parked(&app, tip, 1);
        assert!((Pool::take_wait(&app, tip, Some(branch), &auto).await).is_some());

        // Only its driver knows of the agent in it.
        let (mut session, _script) = script::session(1);
        session.agents_open = true;
        let whose = Parked {
            tip,
            project_id: 1,
            chat_root: chat,
            setup: auto.clone(),
        };
        park(&app, whose, live(&app, session));
        assert!((Pool::take_wait(&app, tip, Some(branch), &auto).await).is_none());
    }

    fn started(task: &str) -> DriverEvent {
        // An agent: it keeps its process as a shell does, and has no record of its own here.
        DriverEvent::Background(BackgroundLine::Started {
            task: task.into(),
            shell: None,
        })
    }

    fn over(task: &str) -> DriverEvent {
        DriverEvent::Background(BackgroundLine::Ended {
            task: task.into(),
            status: ShellStatus::Done,
            exit_code: Some(0),
            output: None,
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_process_with_something_running_is_neither_idle_nor_evicted() {
        let (_dir, app) = app(&[("live_idle_secs", 60)]);
        let busy = parked(&app, 1, 10);
        busy.says.send(started("a")).unwrap();
        busy.says.send(started("b")).unwrap();
        until(|| app.live.any_busy()).await;

        let idle = parked(&app, 2, 20);
        app.store
            .set_setting("global", "live_memory_mb", &0.into())
            .unwrap();
        app.live.trim(&app);
        assert_eq!(tips(&app), [1]);
        until(|| !idle.open()).await;
        app.store
            .set_setting("global", "live_memory_mb", &Value::Null)
            .unwrap();
        tokio::time::sleep(Duration::from_secs(3600)).await;
        assert!(busy.open(), "nor does its time pass");

        busy.says.send(over("a")).unwrap();
        tokio::time::sleep(Duration::from_secs(3600)).await;
        assert!(busy.open(), "one is still running");
        busy.says.send(over("b")).unwrap();
        until(|| !app.live.any_busy()).await;
        tokio::time::sleep(Duration::from_secs(50)).await;
        assert!(
            busy.open(),
            "idle since its last task ended, not since it was parked"
        );
        tokio::time::sleep(Duration::from_secs(20)).await;
        assert!(!busy.open() && tips(&app).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn an_agent_only_the_driver_knows_of_keeps_its_process() {
        let (_dir, app) = app(&[("live_memory_mb", 0), ("live_idle_secs", 60)]);
        let (mut session, script) = script::session(1);
        session.agents_open = true;
        let whose = Parked {
            tip: 1,
            project_id: 1,
            chat_root: 1,
            setup: setup(PermissionMode::Auto),
        };
        park(&app, whose, live(&app, session));
        tokio::time::sleep(Duration::from_secs(3600)).await;
        assert!(script.open() && tips(&app) == [1]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_budget_applies_when_the_last_task_ends() {
        let (_dir, app) = app(&[("live_memory_mb", 0)]);
        // Parked while it runs something, as after a turn that left it.
        let (session, script) = script::session(1);
        let mut running = Running::new(&app, 1);
        for ev in [started("a"), started("b")] {
            let DriverEvent::Background(line) = ev else {
                unreachable!()
            };
            running.on_line(line, 1, &[], true);
        }
        let whose = Parked {
            tip: 1,
            project_id: 1,
            chat_root: 1,
            setup: setup(PermissionMode::Auto),
        };
        let live = Live {
            running,
            ..live(&app, session)
        };
        park(&app, whose, live);
        script.says.send(over("a")).unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(script.open());
        script.says.send(over("b")).unwrap();
        until(|| !script.open()).await;
        assert!(tips(&app).is_empty());
    }

    /// The CLI starts a turn as one of ours begins in the window: ours gets the session if it takes it,
    /// else the CLI's reply is a branch.
    #[tokio::test(start_paused = true)]
    async fn a_turn_of_the_clis_own_waits_for_the_windows_turn_to_take_its_session() {
        for takes in [true, false] {
            let (_dir, app) = app(&[]);
            let project = app.store.add_project("/p", "p").unwrap().id;
            let insert = |parent, role| {
                let done = clerse_protocol::NodeStatus::Done;
                let node = (app.store).insert_node(project, parent, role, done, Default::default());
                node.unwrap().id
            };
            let root = insert(None, clerse_protocol::Role::User);
            let tip = insert(Some(root), clerse_protocol::Role::Assistant);
            let auto = setup(PermissionMode::Auto);
            let whose = Parked {
                tip,
                project_id: project,
                chat_root: root,
                setup: auto.clone(),
            };
            let (session, script) = script::session(1);
            park(&app, whose, live(&app, session));
            let ours = app.claim_turn(Some(root), 1).unwrap();
            script.says.send(DriverEvent::Woken(Woke::Unknown)).unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
            let woken = || {
                let nodes = app.store.list_visible_nodes(project).unwrap();
                nodes.into_iter().find(|n| n.content.woken)
            };
            assert!(woken().is_none());
            if takes {
                assert!(Pool::take(&app, tip, true, &auto).await.is_some());
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
            match woken() {
                None => assert!(takes),
                Some(n) => {
                    assert!(!takes && n.content.branch_head);
                    assert_eq!(n.parent_id, Some(tip));
                    assert_eq!(n.content.text, "Claude went on by itself");
                    assert_eq!(app.work().turns, 2, "it counts, but no limit holds it back");
                }
            }
            drop(ours);
        }
    }

    /// Such a turn comes only while an agent works: it ends with the process.
    #[tokio::test]
    async fn an_agent_is_over_when_the_clis_own_turn_cannot_be_stored() {
        let (_dir, app) = app(&[]);
        let (message, tip) = chat(&app);
        let (session, script) = script::session(1);
        let mut live = live(&app, session);
        live.agents = TurnAgents::new(1, tip);
        let agent = live.agents.on_spawn("a", &serde_json::json!({}), 1);
        live.agents.publish(&app, agent);
        let whose = Parked {
            tip,
            project_id: 1,
            chat_root: message,
            setup: setup(PermissionMode::Auto),
        };
        park(&app, whose, live);
        app.store.refuse_replies();
        script.says.send(DriverEvent::Woken(Woke::Unknown)).unwrap();
        until(|| !script.open()).await;
        until(|| app.work().agents == 0).await;
        let agents = crate::features::agents::list(&app, tip).unwrap();
        assert_eq!(agents[0].status, AgentStatus::Stopped);
        assert_eq!(app.work().turns, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_retired_session_takes_no_turn_and_ends_with_its_last_task() {
        let (_dir, app) = app(&[]);
        let script = parked(&app, 1, 1);
        script.says.send(started("a")).unwrap();
        until(|| app.live.any_busy()).await;
        let (id, ..) = app.live.list()[0];
        app.live.expire(id);
        let auto = setup(PermissionMode::Auto);
        assert!(Pool::take(&app, 1, true, &auto).await.is_none());
        assert!(script.open(), "its task goes on");
        script.says.send(over("a")).unwrap();
        until(|| !script.open() && tips(&app).is_empty()).await;
    }

    /// The process has the folder's hooks, and the user has said "no" to them meanwhile: it may end what
    /// it does, and begins nothing.
    #[tokio::test(start_paused = true)]
    async fn after_a_no_to_the_folder_a_busy_process_starts_no_turn_of_its_own() {
        use crate::features::folder;
        use clerse_protocol::FolderChoice;
        for (choice, begins) in [(FolderChoice::Yes, true), (FolderChoice::No, false)] {
            let (_dir, app) = app(&[]);
            let (_, tip) = chat(&app);
            let mut script = parked(&app, tip, 1);
            script.says.send(started("a")).unwrap();
            script.says.send(started("b")).unwrap();
            until(|| app.live.any_busy()).await;
            folder::answer(&app, 1, clerse_protocol::Driver::Claude, choice, None).unwrap();
            script.says.send(over("a")).unwrap();
            script.says.send(DriverEvent::Woken(Woke::Unknown)).unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
            let nodes = app.store.list_visible_nodes(1).unwrap();
            assert_eq!(nodes.iter().any(|n| n.content.woken), begins);
            if begins {
                continue;
            }
            assert_eq!(script.stdin.try_recv().as_deref(), Ok("interrupt"));
            script.says.send(turn_end()).unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
            assert!(script.open(), "b goes on");
            script.says.send(over("b")).unwrap();
            until(|| !script.open() && tips(&app).is_empty()).await;
        }
    }

    fn turn_end() -> DriverEvent {
        DriverEvent::TurnEnd(TurnEnd {
            end: End::Completed,
            text: String::new(),
            session_id: None,
            usage: serde_json::Value::Null,
            denied: 0,
            cost_turn: None,
            cost_session: None,
            context_follows: false,
        })
    }

    /// The CLI of account 1, which cannot be started, and its idle session.
    fn account_with_session() -> (tempfile::TempDir, Arc<App>, Script) {
        let (dir, app) = app(&[]);
        let gone = dir.path().join("no-claude");
        let gone = gone.to_str().unwrap().into();
        app.store
            .set_setting("global", "claude_bin", &gone)
            .unwrap();
        let cli = crate::features::accounts::cli(&app, 1).unwrap();
        let (session, script) = script::session(1);
        let whose = Parked {
            tip: 7,
            project_id: 1,
            chat_root: 1,
            setup: Setup {
                cli,
                ..setup(PermissionMode::Auto)
            },
        };
        park(&app, whose, live(&app, session));
        (dir, app, script)
    }

    fn five_hours(used: f64) -> Vec<UsageWindow> {
        vec![UsageWindow {
            id: "five_hour".into(),
            label: "Current session".into(),
            group: None,
            used,
            resets_at: None,
        }]
    }

    #[tokio::test(start_paused = true)]
    async fn an_idle_session_that_does_not_say_the_limits_leaves_the_old_ones() {
        let (_dir, app, mut script) = account_with_session();
        let cli = crate::features::accounts::cli(&app, 1).unwrap();
        usage::record(&app, &cli, five_hours(0.3));
        tokio::time::advance(Duration::from_secs(30)).await;
        let before = usage::refresh(&app, Some(1)).unwrap();
        let _question = script.questions.recv().await.unwrap();
        until(|| app.store.usage_limits().unwrap()[0].refresh_failed).await;
        let now = app.store.usage_limits().unwrap();
        assert_eq!(now[0].windows, before[0].windows);
        assert_eq!(now[0].received_at, before[0].received_at);
        assert!(script.open(), "the session stays");
        // The next report is as good as an answer.
        usage::record(&app, &cli, five_hours(0.4));
        assert!(!app.store.usage_limits().unwrap()[0].refresh_failed);
    }

    #[tokio::test(start_paused = true)]
    async fn a_report_that_comes_while_the_limits_are_asked_for_is_newer_than_the_answer() {
        let (_dir, app, mut script) = account_with_session();
        let cli = crate::features::accounts::cli(&app, 1).unwrap();
        usage::refresh(&app, None).unwrap();
        let Some(Question::Usage(answer)) = script.questions.recv().await else {
            panic!("asked for the limits");
        };
        tokio::time::advance(Duration::from_secs(1)).await;
        usage::record(&app, &cli, five_hours(0.9));
        let week = UsageWindow {
            id: "seven_day".into(),
            ..five_hours(0.2).remove(0)
        };
        let mut windows = five_hours(0.1);
        windows.push(week);
        answer.send(windows).unwrap();
        until(|| app.store.usage_limits().unwrap()[0].windows.len() == 2).await;
        let used: Vec<_> = (app.store.usage_limits().unwrap()[0].windows.iter())
            .map(|w| w.used)
            .collect();
        assert_eq!(used, [0.9, 0.2]);
    }
}
