//! Sessions kept between turns (ADR 0009). A session has one owner: its `Turn` while one runs, else
//! its [`watch`] task here. Dropping it kills its process.

use crate::App;
use crate::control::paths;
use crate::control::permissions::{self, Asks, Decided};
use crate::drivers::event::{DriverEvent, Woke};
use crate::drivers::{self, AnySession, Purpose, Question, Setup, Stop, Users, process};
use crate::errors::internal;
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
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::Instant;

/// `global/live_memory_mb`: for all idle processes together; 0 keeps none.
const DEFAULT_MEMORY_MB: u64 = 4096;
pub(crate) const MAX_MEMORY_MB: u64 = 1024 * 1024;
/// `global/live_idle_secs`: 1-86400.
pub(crate) const DEFAULT_IDLE_SECS: u64 = 3600;
const LOOK_SECS: u64 = 60;
/// How long a turn of the CLI's own waits for its window's turn to take the session.
const TAKE_WAIT: Duration = Duration::from_secs(1);
/// How long until a turn of the CLI's own that could not be stored is stored again.
const STORE_AGAIN: Duration = Duration::from_secs(5);

/// In this order: the process dies before anything of it is said to be over.
pub(crate) struct Live {
    pub session: AnySession,
    pub running: Running,
    pub agents: TurnAgents,
    pub asks: Asks,
    /// A turn the CLI started by itself runs in it, and has no reply yet.
    pub woken: Option<Woke>,
}

struct Idle {
    id: u64,
    tip: NodeId,
    setup: Setup,
    /// Sessions can share one.
    pid: Option<u32>,
    /// The sessions of that process, those with a turn too.
    users: Option<Users>,
    busy: Busy,
    agents: Arc<AtomicBool>,
    /// No turn goes on in it: it ends once nothing runs in it any more.
    retired: bool,
    /// Asks the task for the session. Dropped unasked, the session is dropped too.
    give_back: oneshot::Sender<oneshot::Sender<Live>>,
    questions: mpsc::UnboundedSender<Question>,
    stop: Arc<Notify>,
    /// Told to stop by the user, and not over yet: no turn gets it.
    stopping: Arc<AtomicBool>,
}

impl Idle {
    fn rests(&self) -> bool {
        !self.busy.is() && !self.agents.load(Ordering::Relaxed)
    }
}

/// In bytes; one that cannot be read is missing.
type Memory = Arc<dyn Fn(&[u32]) -> HashMap<u32, u64> + Send + Sync>;

pub(crate) struct Pool {
    /// Least recently used first.
    idle: Mutex<Vec<Idle>>,
    /// [`keep`] runs. Changed only with `idle` locked.
    kept: AtomicBool,
    look: Notify,
    idle_for: tokio::sync::watch::Sender<Duration>,
    memory: Memory,
    next_id: AtomicU64,
    /// Tips whose turn is over but still holds the session: a turn from there waits for it. `true`:
    /// the user has stopped its agents meanwhile.
    settling: Mutex<HashMap<NodeId, bool>>,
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
            .insert(tip, false);
        Settling(app.clone(), tip)
    }

    fn idle(&self) -> MutexGuard<'_, Vec<Idle>> {
        self.idle.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits for a turn that is just finishing with that session. A window other than `tip`'s gets
    /// no process in which something runs: a Stop there could end it.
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
            changed.as_mut().enable();
            // Asked before the pool is: a turn parks its session first and then stops settling.
            let settling = pool
                .settling
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key(&tip);
            if let Some(w) = Self::take(app, tip, own, wanted).await {
                return Some(w);
            }
            if !settling {
                return None;
            }
            changed.await;
        }
    }

    /// `own`: it may have something running.
    async fn take(app: &App, tip: NodeId, own: bool, wanted: &Setup) -> Option<Live> {
        /// Given up on with the session already on its way, it is over like any other.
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
                let may = (own || p.rests()) && !p.stopping.load(Ordering::Relaxed);
                p.tip == tip && may && !p.retired && drivers::fits(&p.setup, wanted)
            })?;
            idle.remove(i)
        };
        let (tx, rx) = oneshot::channel();
        let mut coming = Coming(app, rx);
        entry.give_back.send(tx).ok()?;
        (&mut coming.1).await.ok()
    }

    /// The user's Stop in the window of `node`, for the sessions there that no turn has. Err: it cannot
    /// be read whether some agents work there, and they run on; those known to are stopped all the same.
    pub(crate) fn stop_agents(app: &App, node: NodeId) -> Result<(), RpcError> {
        let unread = Cell::new(None);
        let head = |id| app.store.window_head(id);
        let here = |tip| match head(node).and_then(|of_node| Ok(of_node == head(tip)?)) {
            Ok(here) => here,
            Err(e) => {
                let why =
                    format!("agents may still run in this chat, its messages cannot be read: {e}");
                unread.set(Some(internal(why)));
                false
            }
        };
        {
            let tips = app.live.settling.lock();
            for (tip, stopped) in tips.unwrap_or_else(|e| e.into_inner()).iter_mut() {
                *stopped |= here(*tip);
            }
        }
        app.live.stop_in(here);
        unread.into_inner().map_or(Ok(()), Err)
    }

    fn stop_in(&self, here: impl Fn(NodeId) -> bool) {
        // With the lock held under which a session is taken away: see `watch`.
        for p in self.idle().iter() {
            if p.agents.load(Ordering::Relaxed) && here(p.tip) {
                p.stopping.store(true, Ordering::Relaxed);
                p.stop.notify_one();
            }
        }
    }

    /// To the idle session of `cli` that produced `tip`, else to the last used one. False: there is
    /// none. If the session goes meanwhile, the question is dropped.
    pub(crate) fn ask(&self, cli: &Cli, tip: Option<NodeId>, question: Question) -> bool {
        let idle = self.idle();
        let one =
            (idle.iter().rev()).find(|p| p.setup.cli == *cli && tip.is_none_or(|tip| tip == p.tip));
        one.is_some_and(|p| p.questions.send(question).is_ok())
    }

    pub(crate) fn is_settling(&self, tip: NodeId) -> bool {
        (self.settling.lock().unwrap_or_else(|e| e.into_inner())).contains_key(&tip)
    }

    pub(crate) async fn settled(&self) {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let none = (self.settling.lock().unwrap_or_else(|e| e.into_inner())).is_empty();
            if none {
                return;
            }
            changed.await;
        }
    }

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

    fn used_until_now(&self, id: u64) {
        let mut idle = self.idle();
        if let Some(i) = idle.iter().position(|p| p.id == id) {
            let entry = idle.remove(i);
            idle.push(entry);
        }
    }

    pub(crate) fn list(&self) -> Vec<(u64, NodeId, Purpose)> {
        self.idle()
            .iter()
            .map(|p| (p.id, p.tip, p.setup.purpose.clone()))
            .collect()
    }

    /// At once, or when nothing runs in it any more.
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

    pub(crate) fn end_resting(&self, gone: impl Fn(NodeId) -> bool) {
        let ended: Vec<Idle> = (self.idle())
            .extract_if(.., |p| gone(p.tip) && p.rests())
            .collect();
        drop(ended);
    }

    /// False: it was not here any more.
    fn remove(&self, id: u64) -> bool {
        let mut idle = self.idle();
        let was = idle.len();
        idle.retain(|p| p.id != id);
        idle.len() < was
    }

    fn is_retired(&self, id: u64) -> bool {
        self.idle().iter().any(|p| p.id == id && p.retired)
    }

    #[cfg(test)]
    fn any_busy(&self) -> bool {
        self.idle().iter().any(|p| p.busy.is())
    }
}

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
        // Some may have been taken for a turn meanwhile, or ended.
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

/// `None`: it cannot be read.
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

pub(crate) struct Parked {
    pub tip: NodeId,
    pub project_id: ProjectId,
    pub chat_root: NodeId,
    pub setup: Setup,
}

impl Parked {
    pub(crate) fn mode(&self) -> PermissionMode {
        match self.setup.purpose {
            Purpose::Chat { mode } => mode,
            Purpose::Aside | Purpose::Describe | Purpose::Question => Default::default(),
        }
    }
}

/// Returns the session's id here.
pub(crate) fn park(app: &Arc<App>, whose: Parked, live: Live) -> u64 {
    park_until(app, whose, live, None, false)
}

/// `store_at`: when the turn that its CLI has started is stored again. `stopped`: by the user, before that.
pub(super) fn park_until(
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
    {
        let mut idle = app.live.idle();
        // Under the lock: a Stop has left its mark here by now, or finds the entry.
        let settling = app.live.settling.lock();
        let settling = settling.unwrap_or_else(|e| e.into_inner());
        let stopped = stopped || settling.get(&whose.tip) == Some(&true);
        drop(settling);
        if stopped {
            stop.notify_one();
        }
        let stopping = stopped && agents.load(Ordering::Relaxed);
        let stopping = Arc::new(AtomicBool::new(stopping));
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
            stopping: stopping.clone(),
        });
        // Under the lock: a session that ends at once has to find its entry, to remove it.
        app.spawn(watch(
            app.clone(),
            id,
            whose,
            live,
            (asked, to_ask, stop),
            (agents, stopping),
            store_at,
        ));
        if !app.live.kept.swap(true, Ordering::Relaxed) {
            app.spawn(keep(app.clone()));
        }
    }
    app.live.trim(app);
    id
}

fn agents_need(live: &Live) -> bool {
    live.woken.is_some() || live.session.agents_open()
}

/// Not one that has ended with a reply still to be stored: the turn that asked starts a process, and that
/// reply gets its place.
fn give(app: &Arc<App>, whose: Parked, mut live: Live, back: oneshot::Sender<Live>) {
    if live.woken.is_some() && live.session.has_exited() {
        drop(back);
        park(app, whose, live);
        return;
    }
    if let Err(live) = back.send(live) {
        // The turn that asked was stopped meanwhile, and a Stop ends the agents of the window.
        park_until(app, whose, live, None, true);
    }
}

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
    (has_agents, stopping): (Arc<AtomicBool>, Arc<AtomicBool>),
    store_at: Option<Instant>,
) {
    let mut limit = app.live.idle_for.subscribe();
    let mut idle_since = Instant::now();
    let timer = tokio::time::sleep(*limit.borrow());
    tokio::pin!(timer);
    let busy = live.running.busy().clone();
    // Its window's turn had its time to take the session.
    let mut apart = false;
    // When the CLI's own turn, interrupted here, must have ended.
    let mut ends_by = None;
    // When the agents, stopped by the user, must be over.
    let mut agents_by = None;
    let mut worked = false;
    if let Some(at) = store_at {
        // Nothing is read meanwhile: what the CLI says belongs to the reply that is to be stored.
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
                task = live.running.stop_asked() => live.session.stop_task(&task),
                decided = live.asks.decided() => {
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
        if !agents_need(&live) && ends_by.is_none() {
            stopping.store(false, Ordering::Relaxed);
        }
        let works = busy.is() || has_agents.load(Ordering::Relaxed);
        if worked && !works {
            if app.live.is_retired(id) {
                break;
            }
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
                        place.slot.cancel.notify_one();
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
            task = running.stop_asked() => session.stop_task(&task),
            decided = asks.decided() => tell_decided(&app, decided, agents, session),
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
                Ok(_) => {}
                Err(_) => break,
                }
            }
        }
    }
    over(&app, id, live);
}

fn tell_decided(app: &App, decided: Decided, agents: &mut TurnAgents, session: &mut AnySession) {
    if let Some(update) = decided.update {
        agents.answer_tool(app, &update);
    }
    if let Some(verdict) = decided.verdict {
        session.answer(verdict);
    }
}

fn over(app: &App, id: u64, mut live: Live) {
    reports::owe(app, &live.session, &live.agents);
    drop(live.session);
    live.agents.settle(app, AgentStatus::Stopped);
    app.live.remove(id);
}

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

/// Tried again, unless the user has `stopped` it. The user hears of it the `first` time.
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

/// A turn nobody sent for that its driver could not hold must not go on unseen.
pub(crate) fn self_turn(session: &mut AnySession) {
    eprintln!(
        "clerse-daemon: process {:?} started a turn on its own; killed",
        session.pid()
    );
    session.kill();
}

#[cfg(test)]
mod tests;
