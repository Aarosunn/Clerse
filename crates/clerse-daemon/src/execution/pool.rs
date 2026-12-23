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
use crate::control::permissions::{self, Asks, Decided};
use crate::drivers::event::{DriverEvent, Woke};
use crate::drivers::{self, AnySession, Purpose, Question, Setup, Stop, Users, process};
use crate::execution::reply;
use crate::execution::start::{NoPlace, OwnPlace, own_place, start_own_turn};
use crate::execution::turn::{add_own_turn, stop_pending};
use crate::features::accounts::Cli;
use crate::features::agents::TurnAgents;
use crate::features::shells::{Busy, Running};
use crate::features::{commands, mode, reports, usage};
use clerse_protocol::{
    AgentStatus, EndReason, ErrorCode, Event, NodeId, PermissionMode, ProjectId, RpcError,
};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::Instant;

/// `global/live_memory_mb`: what all idle processes together may use; 0 keeps none.
const DEFAULT_MEMORY_MB: u64 = 4096;
pub(crate) const MAX_MEMORY_MB: u64 = 1024 * 1024;
/// `global/live_idle_secs`: an idle process is killed after this (1-86400, default 1 hour).
const DEFAULT_IDLE_SECS: u64 = 3600;
/// How often the memory of the idle ones is looked at: it can grow without a turn.
const LOOK_SECS: u64 = 60;
/// How long a turn of the CLI's own waits for the turn that runs in its window to take its session.
const TAKE_WAIT: Duration = Duration::from_secs(1);
/// How long until a turn of the CLI's own that could not be stored is stored again.
const STORE_AGAIN: Duration = Duration::from_secs(5);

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
    /// See [`agents_need`].
    agents: Arc<AtomicBool>,
    /// No turn goes on in it: it ends once nothing runs in it any more.
    retired: bool,
    /// Asks the task for the session. Dropped unasked, the session is dropped too.
    give_back: oneshot::Sender<oneshot::Sender<Live>>,
    /// For the session ([`Pool::ask`]).
    questions: mpsc::UnboundedSender<Question>,
    /// The user stops its agents ([`Pool::stop_agents`]).
    stop: Arc<Notify>,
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

    /// The user's Stop in the window `head`, where no turn runs: ends the agents that work in its idle
    /// sessions, and what these would still have woken the CLI for.
    pub(crate) fn stop_agents(app: &Arc<App>, head: NodeId) {
        let here = |tip: NodeId| mode::window_head(&app.store, tip).is_ok_and(|h| h == head);
        let settling: Vec<NodeId> = {
            let tips = app.live.settling.lock();
            let tips = tips.unwrap_or_else(|e| e.into_inner());
            tips.iter().copied().filter(|t| here(*t)).collect()
        };
        app.live.stop_in(here);
        if !settling.is_empty() {
            // The reply is over, and its session is parked in a moment.
            let app = app.clone();
            app.clone().spawn(async move {
                app.live.settled().await;
                app.live.stop_in(|tip| settling.contains(&tip));
            });
        }
    }

    /// Stops the agents of the idle sessions whose tip is `here`.
    fn stop_in(&self, here: impl Fn(NodeId) -> bool) {
        // With the lock held under which a session is taken away: see `watch`.
        for p in self.idle().iter() {
            if p.agents.load(Ordering::Relaxed) && here(p.tip) {
                p.stop.notify_one();
            }
        }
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
        if let Some(set) = idle_for(app) {
            (self.idle_for).send_if_modified(|now| std::mem::replace(now, set) != set);
        }
        if budget(app) == 0 {
            let evicted = over_budget(&mut self.idle(), 0, &HashMap::new());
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

    /// Ends the sessions in which nothing runs and whose tip is `gone`: deleted. The next message after
    /// an undo starts a process that resumes.
    pub(crate) fn end_resting(&self, gone: impl Fn(NodeId) -> bool) {
        let ended: Vec<Idle> = (self.idle())
            .extract_if(.., |p| gone(p.tip) && p.rests())
            .collect();
        drop(ended);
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
fn over_budget(idle: &mut Vec<Idle>, budget: u64, used: &HashMap<u32, u64>) -> Vec<Idle> {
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
        let evicted = over_budget(&mut app.live.idle(), budget, &used);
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

/// `global/<key>`, or `default` if it is not set. `None`: it cannot be read.
fn setting(app: &App, key: &str, default: u64) -> Option<u64> {
    let set = app.store.global(key);
    let set = set.inspect_err(|e| eprintln!("clerse-daemon: {e}")).ok()?;
    Some(set.unwrap_or(default))
}

/// In bytes. While the setting cannot be read, no process ends for its memory.
fn budget(app: &App) -> u64 {
    let set = setting(app, "live_memory_mb", DEFAULT_MEMORY_MB);
    set.map_or(u64::MAX, |mb| mb.min(MAX_MEMORY_MB) * 1024 * 1024)
}

fn idle_for(app: &App) -> Option<Duration> {
    let set = setting(app, "live_idle_secs", DEFAULT_IDLE_SECS)?;
    Some(Duration::from_secs(set.clamp(1, 86_400)))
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
    park_until(app, whose, live, None, false)
}

/// [`park`]; `store_at`: the turn that its CLI has started could not be stored, and is again then.
/// `stopped`: the user's Stop for that turn came before.
fn park_until(
    app: &Arc<App>,
    whose: Parked,
    live: Live,
    store_at: Option<Instant>,
    stopped: bool,
) -> u64 {
    let id = app.live.next_id.fetch_add(1, Ordering::Relaxed);
    let (give_back, asked) = oneshot::channel();
    let (questions, to_ask) = mpsc::unbounded_channel();
    let agents = Arc::new(AtomicBool::new(agents_need(&live)));
    let stop = Arc::new(Notify::new());
    if stopped {
        stop.notify_one();
    }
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
            stop: stop.clone(),
        });
        // Under the lock: a session that ends at once has to find its entry, to remove it.
        app.spawn(watch(
            app.clone(),
            id,
            whose,
            live,
            (asked, to_ask, stop),
            agents,
            store_at,
        ));
        if !app.live.kept.swap(true, Ordering::Relaxed) {
            app.spawn(keep(app.clone()));
        }
    }
    app.live.trim(app);
    id
}

/// An agent works in it that its driver knows of, or the CLI is about to tell what one has found.
fn agents_need(live: &Live) -> bool {
    live.woken.is_some() || live.session.agents_open()
}

/// Gives a parked session to the turn that asked for it. Not one that has ended with a reply of its own
/// still to be stored: that turn starts a process, and the reply gets its place.
fn give(app: &Arc<App>, whose: Parked, mut live: Live, back: oneshot::Sender<Live>) {
    if live.woken.is_some() && live.session.has_exited() {
        drop(back);
        park(app, whose, live);
        return;
    }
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
    (mut asked, mut to_ask, stop): (
        oneshot::Receiver<oneshot::Sender<Live>>,
        mpsc::UnboundedReceiver<Question>,
        Arc<Notify>,
    ),
    has_agents: Arc<AtomicBool>,
    store_at: Option<Instant>,
) {
    let mut limit = app.live.idle_for.subscribe();
    let mut idle_since = Instant::now();
    let timer = tokio::time::sleep(*limit.borrow());
    tokio::pin!(timer);
    let busy = live.running.busy().clone();
    // Its window's turn had its time to take the session.
    let mut apart = false;
    // A turn of the CLI's own was interrupted here: when it must have ended.
    let mut ends_by = None;
    // The user stopped the agents: when they must be over.
    let mut agents_by = None;
    let mut worked = false;
    if let Some(at) = store_at {
        // Not read meanwhile: what the CLI says is the reply that is to be stored. What the user says to
        // the rest of it is passed on.
        loop {
            tokio::select! {
                biased;
                back = &mut asked => {
                    if let Ok(back) = back {
                        return give(&app, whose, live, back);
                    }
                    return over(&app, id, live);
                }
                _ = stop.notified() => {
                    live.woken = None;
                    match live.session.interrupt() {
                        Stop::Asked(limit) => {
                            ends_by = Some(Instant::now() + limit);
                            agents_by = ends_by;
                        }
                        Stop::MustKill => return over(&app, id, live),
                    }
                    break;
                }
                Some(task) = live.running.stop_asked() => live.session.stop_task(&task),
                Some(decided) = live.asks.decided() => {
                    tell_decided(&app, decided, &mut live.agents, &mut live.session);
                }
                _ = tokio::time::sleep_until(at) => break,
            }
        }
    }
    loop {
        agents_by = agents_by.filter(|_| agents_need(&live));
        (live.running).report_due(live.woken.is_some() || live.session.report_due());
        has_agents.store(agents_need(&live), Ordering::Relaxed);
        let works = busy.is() || has_agents.load(Ordering::Relaxed);
        if worked && !works {
            if app.live.is_retired(id) {
                break;
            }
            // Idle from now on.
            idle_since = Instant::now();
            timer.as_mut().reset(idle_since + *limit.borrow());
            app.live.used_until_now(id);
            app.live.trim(&app);
        }
        worked = works;
        if let Some(woke) = live.woken.take() {
            match own_place(&app, &whose, apart) {
                // No longer here: somebody asked for it.
                Ok(place) if app.live.remove(id) => {
                    if stop_pending(&stop) {
                        place.slot.cancel.notify_one(); // that turn is what there is to stop now
                    }
                    return tell_own_turn(&app, whose, place, woke, live, store_at.is_none());
                }
                Err(NoPlace::Failed(e)) if app.live.remove(id) => {
                    let stopped = stop_pending(&stop);
                    return store_later(&app, whose, live, woke, &e, store_at.is_none(), stopped);
                }
                Ok(_) | Err(NoPlace::Busy | NoPlace::Failed(_)) => {
                    // Not read meanwhile: what the CLI says is for who gets the session.
                    match tokio::time::timeout(TAKE_WAIT, &mut asked).await {
                        Ok(Ok(back)) => {
                            live.woken = Some(woke);
                            return give(&app, whose, live, back);
                        }
                        Ok(Err(_)) => break,
                        Err(_) => (live.woken, apart) = (Some(woke), true),
                    }
                    continue;
                }
                Err(NoPlace::Never) => {
                    // Before the interrupt: after it nothing counts as due any more.
                    reports::owe(&app, &live.session, &live.agents);
                    match live.session.interrupt() {
                        Stop::Asked(limit) => ends_by = Some(Instant::now() + limit),
                        Stop::MustKill => break,
                    }
                }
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
            _ = tokio::time::sleep_until(ends_by.unwrap_or_else(Instant::now)),
                if ends_by.is_some() => break,
            _ = tokio::time::sleep_until(agents_by.unwrap_or_else(Instant::now)),
                if agents_by.is_some() =>
            {
                eprintln!("clerse-daemon: process {:?}: its agents do not stop; killed", session.pid());
                break;
            }
            _ = stop.notified(), if agents_by.is_none() => {
                if woken.is_some() || session.agents_open() {
                    match session.interrupt() {
                        Stop::Asked(limit) => {
                            agents_by = Some(Instant::now() + limit);
                        }
                        Stop::MustKill => break,
                    }
                }
            }
            Ok(()) = limit.changed() => {
                timer.as_mut().reset(idle_since + *limit.borrow_and_update());
            }
            _ = &mut timer, if !works => break,
            Some(question) = to_ask.recv() => session.ask(question),
            Some(task) = running.stop_asked() => session.stop_task(&task),
            // Before the CLI, as in a turn.
            Some(decided) = asks.decided() => tell_decided(&app, decided, agents, session),
            said = session.next() => {
                let wakes = matches!(said, Ok(DriverEvent::Woken(_)));
                running.report_due(wakes || session.report_due());
                match said {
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
                    paths::look(&app.looking, &mut ask, &whose.setup.cwd);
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
                Ok(DriverEvent::Warning(text)) => {
                    eprintln!("clerse-daemon: warn: after node {}: {text}", whose.tip);
                }
                Ok(DriverEvent::Notice(text)) => {
                    reply::change_late(&app, whose.tip, |n| {
                        let error = n.content.error.as_mut();
                        error.map(|e| *e = format!("{e}. {text}")).is_some()
                    });
                    reply::notice(&app, whose.project_id, text);
                }
                Ok(_) => {} // about a turn that is over
                Err(_) => break,
                }
            }
        }
    }
    over(&app, id, live);
}

/// What was decided about a request of an agent in a parked session: for the agent's chat, and for the CLI.
fn tell_decided(app: &App, decided: Decided, agents: &mut TurnAgents, session: &mut AnySession) {
    if let Some(update) = decided.update {
        agents.answer_tool(app, &update);
    }
    if let Some(verdict) = decided.verdict {
        session.answer(verdict);
    }
}

/// The parked session `id` ends, and what goes on in it.
fn over(app: &App, id: u64, mut live: Live) {
    reports::owe(app, &live.session, &live.agents);
    drop(live.session);
    live.agents.settle(app, AgentStatus::Stopped);
    app.live.remove(id);
}

/// The turn that the CLI of `live` has started by itself after `woke` gets its reply in `place`, now or
/// later. `first`: nothing was tried before.
fn tell_own_turn(
    app: &Arc<App>,
    whose: Parked,
    place: OwnPlace,
    woke: Woke,
    live: Live,
    first: bool,
) {
    let cancel = place.slot.cancel.clone();
    if let Err(back) = start_own_turn(app, whose, place, &woke, live) {
        let (e, whose, live) = *back;
        // The slot is free again: a Stop that found it has nobody else to hear it.
        store_later(app, whose, live, woke, &e, first, stop_pending(&cancel));
    }
}

/// The turn that the CLI of `live` has started by itself after `woke` could not be stored, because of
/// `e`: it is tried again, unless the user has `stopped` it. The user hears of it the `first` time.
fn store_later(
    app: &Arc<App>,
    whose: Parked,
    live: Live,
    woke: Woke,
    e: &RpcError,
    first: bool,
    stopped: bool,
) {
    let live = Live {
        woken: Some(woke),
        ..live
    };
    if e.code != ErrorCode::Internal {
        // Its place went away just now: a new look says what becomes of the turn.
        park_until(app, whose, live, None, stopped);
        return;
    }
    if first && !stopped {
        tell_unsaved(app, &whose, e);
    }
    let again = Instant::now() + STORE_AGAIN;
    park_until(app, whose, live, Some(again), stopped);
}

fn tell_unsaved(app: &App, whose: &Parked, e: &RpcError) {
    let why = e.message.trim_end_matches('.');
    eprintln!("clerse-daemon: a turn of the CLI's own could not be stored: {why}");
    let message = format!(
        "An agent or a command of a chat has ended, and what the chat says about it could not be \
         saved: {why}. It is tried again every {} seconds.",
        STORE_AGAIN.as_secs()
    );
    let error = Event::Error {
        node_id: None, // the last reply is a good one
        message,
        reason: Some(EndReason::NotSaved),
    };
    app.emit(whose.project_id, error);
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
mod tests;
