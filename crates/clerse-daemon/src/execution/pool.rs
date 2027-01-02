//! Sessions kept between turns (ADR 0009). A session has one owner: its `Turn` while one runs, else
//! its [`watch`] task here. Dropping it kills its process.

use crate::App;
use crate::control::paths;
use crate::control::permissions::{self, Asks, Decided, PermUpdate};
use crate::data::store::DbResult;
use crate::drivers::event::{AgentLine, DriverEvent, Woke};
use crate::drivers::process::Life;
use crate::drivers::remote::Remote;
use crate::drivers::{self, AnySession, Purpose, Question, Setup, Stop, Users, process};
use crate::errors::internal;
use crate::execution::start::{NoPlace, OwnPlace, own_place, phone_place, start_own_turn};
use crate::execution::turn::{add_own_turn, stop_pending};
use crate::execution::{catch_up, reply};
use crate::features::accounts::Cli;
use crate::features::agents::TurnAgents;
use crate::features::remote::PHONE_IS_LEFT;
use crate::features::shells::{Busy, Running};
use crate::features::{agent_tools, chat, commands, mode, reports, session_line, usage};
use clerse_protocol::{
    AgentStatus, EndReason, ErrorCode, Event, NodeId, PermissionMode, ProjectId, RemoteControl,
    RpcError,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::{Instant, timeout};

const DEFAULT_MEMORY_MB: u64 = 4096;
pub(crate) const MAX_MEMORY_MB: u64 = 1024 * 1024;
pub(crate) const DEFAULT_IDLE_SECS: u64 = 3600;
const LOOK_SECS: u64 = 60;
const ENDS_WITHIN: Duration = Duration::from_secs(5);
const TAKE_WAIT: Duration = Duration::from_secs(1);
const STORE_AGAIN: Duration = Duration::from_secs(5);

pub(crate) struct Live {
    pub session: AnySession,
    pub running: Running,
    pub agents: TurnAgents,
    pub asks: Asks,
    pub woken: Option<Woke>,
}

struct Idle {
    id: u64,
    tip: NodeId,
    setup: Setup,
    pid: Option<u32>,
    users: Option<Users>,
    life: Option<Arc<Life>>,
    busy: Busy,
    agents: Arc<AtomicBool>,
    owes_turn: Arc<AtomicBool>,
    retired: bool,
    give_back: oneshot::Sender<oneshot::Sender<Live>>,
    questions: mpsc::UnboundedSender<Question>,
    stop: Arc<Notify>,
    stopping: Arc<AtomicBool>,
    remote: Option<Remote>,
}

impl Idle {
    fn rests(&self) -> bool {
        !self.busy.is()
            && !self.agents.load(Ordering::Relaxed)
            && !self.owes_turn.load(Ordering::Relaxed)
    }

    fn is_remote_on(&self) -> bool {
        self.remote.as_ref().is_some_and(Remote::is_on)
    }

    fn is_reached_by(&self, remote: &Remote) -> bool {
        self.remote.as_ref().is_some_and(|its| its.is_same(remote))
    }

    fn end(self) {
        if let Some(life) = &self.life {
            life.tell_to_end();
        }
    }
}

type Memory = Arc<dyn Fn(&[u32]) -> HashMap<u32, u64> + Send + Sync>;

#[derive(Default)]
struct Rest {
    idle: Vec<Idle>,
    kept: bool,
    settling: HashMap<NodeId, bool>,
    writers: HashMap<String, Arc<Life>>,
}

pub(crate) struct Pool {
    rest: Mutex<Rest>,
    look: Notify,
    idle_for: tokio::sync::watch::Sender<Duration>,
    memory: Memory,
    next_id: AtomicU64,
    changed: Notify,
}

impl Default for Pool {
    fn default() -> Self {
        Self {
            rest: Default::default(),
            look: Default::default(),
            idle_for: tokio::sync::watch::Sender::new(Duration::from_secs(DEFAULT_IDLE_SECS)),
            memory: Arc::new(process::memory),
            next_id: Default::default(),
            changed: Default::default(),
        }
    }
}

pub(crate) struct Settling(Arc<App>, NodeId);
impl Drop for Settling {
    fn drop(&mut self) {
        self.0.live.rest().settling.remove(&self.1);
        self.0.live.changed.notify_waiters();
        self.0.inbox_changed.notify_waiters();
    }
}

impl Pool {
    pub(crate) fn settling(app: &Arc<App>, tip: NodeId) -> Settling {
        app.live.rest().settling.insert(tip, false);
        Settling(app.clone(), tip)
    }

    fn rest(&self) -> MutexGuard<'_, Rest> {
        self.rest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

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
            let settling = pool.rest().settling.contains_key(&tip);
            if !own
                && (session_line::may_be_open_elsewhere(app, tip).await
                    || catch_up::may_hold_more(app, tip).await)
            {
                return None;
            }
            if let Some(w) = Self::take(app, tip, own, wanted).await {
                return Some(w);
            }
            if !settling {
                return None;
            }
            changed.await;
        }
    }

    pub(crate) fn hears(&self, from: &AnySession, said: &DriverEvent) {
        let named = match said {
            DriverEvent::Opened { session_id } => Some(session_id),
            DriverEvent::TurnEnd(end) => end.session_id.as_ref(),
            _ => None,
        };
        if let (Some(session), Some(life)) = (named, from.life()) {
            self.writes(session, life);
        }
    }

    pub(crate) fn writes(&self, session: &str, life: &Arc<Life>) {
        let writers = &mut self.rest().writers;
        writers.retain(|_, other| !other.has_ended());
        writers.insert(session.to_owned(), life.clone());
    }

    /// `false`: a process still works in `session`, or its end is not known (ADR 0045).
    pub(crate) async fn alone(&self, session: &str, is_old: impl Fn(NodeId) -> bool) -> bool {
        let Some(writer) = self.rest().writers.get(session).cloned() else {
            return true;
        };
        let is_writer = |p: &Idle| (p.life.iter()).any(|life| Arc::ptr_eq(life, &writer));
        let tips: Vec<NodeId> = (self.rest().idle.iter())
            .filter(|p| is_writer(p))
            .map(|p| p.tip)
            .collect();
        let old: Vec<NodeId> = tips.into_iter().filter(|tip| is_old(*tip)).collect();
        self.end_those_resting(|p| is_writer(p) && old.contains(&p.tip));
        let ends = writer.is_told_to_end() || writer.has_ended();
        ends && timeout(ENDS_WITHIN, writer.surely_ended()).await == Ok(true)
    }

    async fn take(app: &App, tip: NodeId, own: bool, wanted: &Setup) -> Option<Live> {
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
            let idle = &mut app.live.rest().idle;
            let i = idle.iter().position(|p| {
                let may =
                    (own || p.rests() && !p.is_remote_on()) && !p.stopping.load(Ordering::Relaxed);
                p.tip == tip && may && !p.retired && drivers::fits(&p.setup, wanted)
            })?;
            idle.remove(i)
        };
        let (tx, rx) = oneshot::channel();
        let mut coming = Coming(app, rx);
        entry.give_back.send(tx).ok()?;
        (&mut coming.1).await.ok()
    }

    pub(crate) fn stop_agents(app: &App, node: NodeId) -> Result<(), RpcError> {
        let head = |id| app.store.window_head(id);
        let here = |tip| Ok(head(node)? == head(tip)?);
        or_unread(here, |here| app.live.stop_in(here))
    }

    pub(crate) fn stop_what_follows(app: &App, reply: NodeId) -> Result<(), RpcError> {
        let follows = |tip| reports::lead_from(&app.store, reply, tip);
        or_unread(follows, |follows| {
            app.cancel_reports(follows);
            app.live.stop_in(follows);
        })
    }

    fn stop_in(&self, here: impl Fn(NodeId) -> bool) {
        let mut rest = self.rest();
        for (tip, stopped) in &mut rest.settling {
            *stopped |= here(*tip);
        }
        for p in &rest.idle {
            if p.agents.load(Ordering::Relaxed) && here(p.tip) {
                p.stopping.store(true, Ordering::Relaxed);
                p.stop.notify_one();
            }
        }
    }

    pub(crate) fn ask(&self, cli: &Cli, tip: Option<NodeId>, question: Question) -> bool {
        let rest = self.rest();
        let one = (rest.idle.iter().rev())
            .find(|p| p.setup.cli == *cli && tip.is_none_or(|tip| tip == p.tip));
        one.is_some_and(|p| p.questions.send(question).is_ok())
    }

    pub(crate) fn is_settling(&self, tip: NodeId) -> bool {
        self.rest().settling.contains_key(&tip)
    }

    pub(crate) async fn settled(&self) {
        self.until(<[NodeId]>::is_empty).await;
    }

    pub(crate) async fn have_settled(&self, which: impl Fn(NodeId) -> bool) {
        self.until(|tips| !tips.iter().any(|tip| which(*tip))).await;
    }

    async fn until(&self, is: impl Fn(&[NodeId]) -> bool) {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let tips: Vec<NodeId> = self.rest().settling.keys().copied().collect();
            if is(&tips) {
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
            let evicted = over_budget(&mut self.rest().idle, 0, &HashMap::new());
            evicted.into_iter().for_each(Idle::end);
        }
        self.look.notify_one();
    }

    fn used_until_now(&self, id: u64) {
        let idle = &mut self.rest().idle;
        if let Some(i) = idle.iter().position(|p| p.id == id) {
            let entry = idle.remove(i);
            idle.push(entry);
        }
    }

    pub(crate) fn list(&self) -> Vec<(u64, NodeId, Setup)> {
        (self.rest().idle.iter())
            .map(|p| (p.id, p.tip, p.setup.clone()))
            .collect()
    }

    pub(crate) fn at_work(&self) -> Vec<NodeId> {
        let at_work =
            |p: &&Idle| p.agents.load(Ordering::Relaxed) || p.owes_turn.load(Ordering::Relaxed);
        (self.rest().idle.iter().filter(at_work))
            .map(|p| p.tip)
            .collect()
    }

    pub(crate) fn may_tell_by_themselves(&self) -> Vec<NodeId> {
        let rest = self.rest();
        let owe = (rest.idle.iter()).filter(|p| p.owes_turn.load(Ordering::Relaxed));
        (rest.settling.keys().copied())
            .chain(owe.map(|p| p.tip))
            .collect()
    }

    pub(crate) fn expire(&self, id: u64) {
        let gone = {
            let idle = &mut self.rest().idle;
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
        gone.into_iter().for_each(Idle::end);
    }

    pub(crate) fn end_remote(&self, remote: &Remote) {
        let reached = (self.rest().idle.iter())
            .find(|p| p.is_reached_by(remote))
            .map(|p| p.id);
        if let Some(id) = reached {
            self.expire(id);
        }
    }

    pub(crate) fn ends_once_it_rests(&self, remote: &Remote) -> bool {
        let rest = self.rest();
        rest.idle
            .iter()
            .any(|p| p.retired && p.is_reached_by(remote))
    }

    pub(crate) fn end_resting(&self, gone: impl Fn(NodeId) -> bool) -> bool {
        self.end_those_resting(|p| gone(p.tip))
    }

    fn end_those_resting(&self, gone: impl Fn(&Idle) -> bool) -> bool {
        let ended: Vec<Idle> = (self.rest().idle)
            .extract_if(.., |p| gone(p) && p.rests())
            .collect();
        let any = !ended.is_empty();
        ended.into_iter().for_each(Idle::end);
        any
    }

    fn remove(&self, id: u64) -> bool {
        let idle = &mut self.rest().idle;
        let was = idle.len();
        idle.retain(|p| p.id != id);
        idle.len() < was
    }

    fn is_retired(&self, id: u64) -> bool {
        self.rest().idle.iter().any(|p| p.id == id && p.retired)
    }

    #[cfg(test)]
    fn any_busy(&self) -> bool {
        self.rest().idle.iter().any(|p| p.busy.is())
    }
}

fn or_unread(
    which: impl Fn(NodeId) -> DbResult<bool>,
    stop: impl FnOnce(&dyn Fn(NodeId) -> bool),
) -> Result<(), RpcError> {
    let unread = Cell::new(None);
    stop(&|tip| {
        which(tip).unwrap_or_else(|e| {
            let why =
                format!("agents may still run in this chat, its messages cannot be read: {e}");
            unread.set(Some(internal(why)));
            false
        })
    });
    unread.into_inner().map_or(Ok(()), Err)
}

struct IdleProcess {
    pid: Option<u32>,
    sessions: Vec<u64>,
}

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
        let all_parked = |u: &Users| u.sessions(a.sessions.len()) <= a.sessions.len();
        parked.all(|p| p.rests() && !p.is_remote_on() && p.users.as_ref().is_none_or(all_parked))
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
        let budget = budget(&app);
        let pids: Vec<_> = (idle_processes(&app.live.rest().idle).iter())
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
        let evicted = over_budget(&mut app.live.rest().idle, budget, &used);
        evicted.into_iter().for_each(Idle::end);
        {
            let mut rest = app.live.rest();
            if rest.idle.is_empty() {
                rest.kept = false;
                return;
            }
        }
        let wait = Duration::from_secs(LOOK_SECS);
        let _ = tokio::time::timeout(wait, app.live.look.notified()).await;
    }
}

fn setting(app: &App, key: &str, default: u64) -> Option<u64> {
    let set = app.store.global(key);
    let set = set.inspect_err(|e| eprintln!("clerse-daemon: {e}")).ok()?;
    Some(set.unwrap_or(default))
}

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

pub(crate) fn park(app: &Arc<App>, whose: Parked, live: Live) -> u64 {
    park_until(app, whose, live, None, false)
}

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
    let owes_turn = Arc::new(AtomicBool::new(live.session.owes_turn()));
    let stop = Arc::new(Notify::new());
    {
        let mut rest = app.live.rest();
        let stopped = stopped || rest.settling.get(&whose.tip) == Some(&true);
        if stopped {
            stop.notify_one();
        }
        let stopping = stopped && agents.load(Ordering::Relaxed);
        let stopping = Arc::new(AtomicBool::new(stopping));
        rest.idle.push(Idle {
            id,
            tip: whose.tip,
            setup: whose.setup.clone(),
            pid: live.session.pid(),
            users: live.session.users(),
            life: live.session.life().cloned(),
            busy: live.running.busy().clone(),
            agents: agents.clone(),
            owes_turn: owes_turn.clone(),
            retired: false,
            give_back,
            questions,
            stop: stop.clone(),
            stopping: stopping.clone(),
            remote: live.session.remote().cloned(),
        });
        app.spawn(watch(
            app.clone(),
            id,
            whose,
            live,
            (asked, to_ask, stop),
            (agents, owes_turn, stopping),
            store_at,
        ));
        if !std::mem::replace(&mut rest.kept, true) {
            app.spawn(keep(app.clone()));
        }
    }
    app.live.trim(app);
    id
}

fn agents_need(live: &Live) -> bool {
    live.woken.is_some() || live.session.agents_open()
}

fn give(app: &Arc<App>, whose: Parked, mut live: Live, back: oneshot::Sender<Live>) {
    if live.woken.is_some() && live.session.has_exited() {
        drop(back);
        park(app, whose, live);
        return;
    }
    if let Err(live) = back.send(live) {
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
    (has_agents, owes_turn, stopping): (Arc<AtomicBool>, Arc<AtomicBool>, Arc<AtomicBool>),
    store_at: Option<Instant>,
) {
    let mut limit = app.live.idle_for.subscribe();
    let mut idle_since = Instant::now();
    let timer = tokio::time::sleep(*limit.borrow());
    tokio::pin!(timer);
    let busy = live.running.busy().clone();
    let mut apart = false;
    let mut ends_by = None;
    let mut agents_by = None;
    let mut worked = false;
    let remote = live.session.remote().cloned();
    let remote = remote.unwrap_or_else(|| Remote::without_process(RemoteControl::Off));
    let mut remote_changes = remote.changes();
    let mut was_on = remote.is_on();
    if let Some(at) = store_at {
        loop {
            tokio::select! {
                biased;
                back = &mut asked => {
                    if let Ok(back) = back {
                        return give(&app, whose, live, back);
                    }
                    return over(&app, id, whose.project_id, live);
                }
                _ = stop.notified() => {
                    phone_is_left(&app, whose.project_id, live.woken.take().as_ref());
                    match live.session.interrupt() {
                        Stop::Asked(limit) => {
                            ends_by = Some(Instant::now() + limit);
                            agents_by = ends_by;
                        }
                        Stop::MustKill => return over(&app, id, whose.project_id, live),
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
        let owes = live.session.owes_turn();
        if owes_turn.swap(owes, Ordering::Relaxed) && !owes {
            app.inbox_changed.notify_waiters();
        }
        let works =
            busy.is() || has_agents.load(Ordering::Relaxed) || owes_turn.load(Ordering::Relaxed);
        if worked && !works {
            app.inbox_changed.notify_waiters();
            if app.live.is_retired(id) || chat::is_put_away(&app, whose.tip) == Some(true) {
                break;
            }
            idle_since = Instant::now();
            timer.as_mut().reset(idle_since + *limit.borrow());
            app.live.used_until_now(id);
            app.live.trim(&app);
        }
        worked = works;
        let is_on = remote.is_on();
        if was_on && !is_on {
            idle_since = Instant::now();
            timer.as_mut().reset(idle_since + *limit.borrow());
            app.live.used_until_now(id);
            app.live.trim(&app);
        }
        was_on = is_on;
        if let Some(woke) = live.woken.take() {
            let is_from_phone = matches!(woke, Woke::Phone(_));
            let place = match is_from_phone {
                true => phone_place(&app, &whose, apart),
                false => own_place(&app, &whose, apart),
            };
            match place {
                Ok(place) if app.live.remove(id) => {
                    if !is_from_phone && stop_pending(&stop) {
                        place.slot.cancel.notify_one();
                    }
                    return tell_own_turn(&app, whose, place, woke, live, store_at.is_none());
                }
                Err(NoPlace::Failed(e)) if app.live.remove(id) => {
                    let stopped = !is_from_phone && stop_pending(&stop);
                    return store_later(&app, whose, live, woke, &e, store_at.is_none(), stopped);
                }
                Ok(_) | Err(NoPlace::Busy | NoPlace::Failed(_)) => {
                    match tokio::time::timeout(TAKE_WAIT, &mut asked).await {
                        Ok(Ok(back)) => {
                            live.woken = Some(woke);
                            return give(&app, whose, live, back);
                        }
                        Ok(Err(_)) => {
                            live.woken = Some(woke);
                            break;
                        }
                        Err(_) => (live.woken, apart) = (Some(woke), true),
                    }
                    continue;
                }
                Err(NoPlace::Never) => {
                    phone_is_left(&app, whose.project_id, Some(&woke));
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
            _ = &mut timer, if !works && !is_on => break,
            Ok(()) = remote_changes.changed() => {}
            Some(question) = to_ask.recv() => session.ask(question),
            task = running.stop_asked() => session.stop_task(&task),
            decided = asks.decided() => tell_decided(&app, decided, agents, session),
            said = session.next() => {
                let wakes = said.as_ref().is_ok_and(DriverEvent::is_report);
                running.report_due(wakes || session.report_due());
                owes_turn.fetch_or(session.owes_turn(), Ordering::Relaxed);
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
                    if let AgentLine::ToolResult(l) = &line {
                        asks.call_over(&l.tool_use_id);
                    }
                    agents.on_event(&app, line, whose.setup.cwd(), None);
                }
                Ok(DriverEvent::Ask(ask)) if ends_by.is_some() && ask.agent.is_none() => {}
                Ok(DriverEvent::Ask(mut ask)) => {
                    paths::look(&app.looking, &mut ask, whose.setup.cwd());
                    let tool = agent_tools::acting(&ask.tool);
                    agent_tools::says_nothing_is_done(&mut ask, tool);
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
                Ok(DriverEvent::PhoneAnswered(ask)) => {
                    settled_again(&app, agents, asks.phone_answered(ask));
                }
                Ok(DriverEvent::YesNotSaid { ask, told_no, why }) => {
                    settled_again(&app, agents, asks.yes_not_said(ask, told_no, &why));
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
    over(&app, id, whose.project_id, live);
}

fn tell_decided(app: &App, decided: Decided, agents: &mut TurnAgents, session: &mut AnySession) {
    if let Some(update) = decided.update {
        agents.answer_tool(app, &update);
    }
    if let Some(verdict) = decided.verdict {
        session.answer(verdict);
    }
}

fn settled_again(app: &App, agents: &mut TurnAgents, settled: Option<(NodeId, PermUpdate)>) {
    if let Some((node, update)) = settled
        && !agents.answer_tool(app, &update)
    {
        reply::answer_late(app, node, &update);
    }
}

fn phone_is_left(app: &App, project: ProjectId, woke: Option<&Woke>) {
    if matches!(woke, Some(Woke::Phone(_))) {
        reply::notice(app, project, PHONE_IS_LEFT.into());
    }
}

fn over(app: &App, id: u64, project: ProjectId, mut live: Live) {
    phone_is_left(app, project, live.woken.as_ref());
    reports::owe(app, &live.session, &live.agents);
    drop(live.session);
    live.agents.settle(app, AgentStatus::Stopped);
    app.live.remove(id);
    app.inbox_changed.notify_waiters();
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
        store_later(app, whose, live, woke, &e, first, stop_pending(&cancel));
    }
}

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
        park_until(app, whose, live, None, stopped);
        return;
    }
    if first && !stopped {
        tell_unsaved(app, &whose, woke_is(&live), e);
    }
    let again = Instant::now() + STORE_AGAIN;
    park_until(app, whose, live, Some(again), stopped);
}

fn woke_is(live: &Live) -> &'static str {
    match live.woken {
        Some(Woke::Phone(_)) => "A message came from your phone, and it",
        _ => "An agent or a command of a chat has ended, and what the chat says about it",
    }
}

fn tell_unsaved(app: &App, whose: &Parked, what: &str, e: &RpcError) {
    let why = e.message.trim_end_matches('.');
    eprintln!("clerse-daemon: a turn of the CLI's own could not be stored: {why}");
    let message = format!(
        "{what} could not be saved: {why}. It is tried again every {} seconds.",
        STORE_AGAIN.as_secs()
    );
    let error = Event::Error {
        node_id: None,
        message,
        reason: Some(EndReason::NotSaved),
    };
    app.emit(whose.project_id, error);
}

pub(crate) fn self_turn(session: &mut AnySession) {
    eprintln!(
        "clerse-daemon: process {:?} started a turn on its own; killed",
        session.pid()
    );
    session.kill();
}

#[cfg(test)]
mod tests;
