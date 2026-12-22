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

use crate::App;
use crate::control::paths;
use crate::control::permissions::{self, Asks};
use crate::drivers::event::{DriverEvent, Woke};
use crate::drivers::{self, AnySession, Purpose, Question, Setup, Stop};
use crate::execution::reply;
use crate::execution::start::{NoPlace, own_place, start_own_turn};
use crate::execution::turn::add_own_turn;
use crate::features::accounts::Cli;
use crate::features::agents::TurnAgents;
use crate::features::shells::{Busy, Running};
use crate::features::{commands, mode, usage};
use clerse_protocol::{AgentStatus, NodeId, PermissionMode, ProjectId};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{Notify, mpsc, oneshot};

/// `global/max_live_processes`: idle processes kept (0-8, default 3, LRU).
const DEFAULT_MAX_LIVE: usize = 3;
/// `global/live_idle_secs`: an idle process is killed after this (1-86400, default 10 minutes).
const DEFAULT_IDLE_SECS: u64 = 600;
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
    busy: Busy,
    /// No turn goes on in it: it ends once nothing runs in it any more.
    retired: bool,
    /// Asks the task for the session. Dropped unasked, the session is dropped too.
    give_back: oneshot::Sender<oneshot::Sender<Live>>,
    /// For the session ([`Pool::ask`]).
    questions: mpsc::UnboundedSender<Question>,
}

/// Idle sessions, least recently used first.
#[derive(Default)]
pub(crate) struct Pool {
    idle: Mutex<Vec<Idle>>,
    next_id: AtomicU64,
    /// Tips whose turn has its result but still holds the session (waiting for the context
    /// answer, up to 3 s). A turn from such a tip waits for it instead of forking.
    settling: Mutex<HashSet<NodeId>>,
    changed: Notify,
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
        window: NodeId,
        wanted: &Setup,
    ) -> Option<Live> {
        let pool = &app.live;
        let own = mode::window_head(&app.store, tip).is_ok_and(|head| head == window);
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
            if !own && pool.is_busy(tip) {
                return None;
            }
            if let Some(w) = Self::take(app, tip, wanted).await {
                return Some(w);
            }
            if !settling {
                return None;
            }
            changed.await;
        }
    }

    /// The idle session that last produced `tip`, if it can run a turn as `wanted` and still lives.
    async fn take(app: &App, tip: NodeId, wanted: &Setup) -> Option<Live> {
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
            let i = (idle.iter())
                .position(|p| p.tip == tip && !p.retired && drivers::fits(&p.setup, wanted))?;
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

    /// Ends the least recently used sessions until at most `cap` processes are idle (the cap was
    /// lowered).
    pub(crate) fn trim(&self, cap: usize) {
        let evicted = over(&mut self.idle(), cap);
        drop(evicted);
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
                Some(i) if idle[i].busy.is() => {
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

    /// Something runs in the idle session that last produced `tip`.
    fn is_busy(&self, tip: NodeId) -> bool {
        self.idle().iter().any(|p| p.tip == tip && p.busy.is())
    }

    /// Something runs in the background of a process without a turn.
    #[cfg(test)]
    fn any_busy(&self) -> bool {
        self.idle().iter().any(|p| p.busy.is())
    }
}

/// Takes the least recently used out until those left have at most `cap` idle processes.
fn over(idle: &mut Vec<Idle>, cap: usize) -> Vec<Idle> {
    let mut cut = vec![];
    loop {
        let rests = |p: &&Idle| !p.busy.is();
        let processes: HashSet<_> = idle.iter().filter(rests).map(|p| p.pid).collect();
        let oldest = idle.iter().position(|p| !p.busy.is());
        match oldest {
            Some(i) if processes.len() > cap => cut.push(idle.remove(i)),
            _ => return cut,
        }
    }
}

fn setting_u64(app: &App, key: &str) -> Option<u64> {
    app.store
        .get_setting("global", key)
        .ok()
        .flatten()?
        .as_u64()
}

pub(crate) fn max_live(app: &App) -> usize {
    setting_u64(app, "max_live_processes").map_or(DEFAULT_MAX_LIVE, |n| n.min(8) as usize)
}

pub(crate) fn idle_for(app: &App) -> Duration {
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

/// Keep a finished turn's session for the next turn from its node; ends the least recently used
/// beyond the cap. Returns its id here.
pub(crate) fn park(app: &Arc<App>, whose: Parked, live: Live) -> u64 {
    // Read before the pool is locked: its lock and the store's are never nested.
    let (cap, limit) = (max_live(app), idle_for(app));
    let id = app.live.next_id.fetch_add(1, Ordering::Relaxed);
    let (give_back, asked) = oneshot::channel();
    let (questions, to_ask) = mpsc::unbounded_channel();
    let evicted = {
        let mut idle = app.live.idle();
        idle.push(Idle {
            id,
            tip: whose.tip,
            setup: whose.setup.clone(),
            pid: live.session.pid(),
            busy: live.running.busy().clone(),
            retired: false,
            give_back,
            questions,
        });
        // Under the lock: a session that ends at once has to find its entry, to remove it.
        app.spawn(watch(app.clone(), id, whose, live, (asked, to_ask), limit));
        over(&mut idle, cap)
    };
    drop(evicted);
    id
}

/// Gives a parked session to the turn that asked for it.
fn give(app: &Arc<App>, whose: Parked, live: Live, back: oneshot::Sender<Live>) {
    if let Err(live) = back.send(live) {
        // The turn that asked was stopped meanwhile: it stays for the next one.
        park(app, whose, live);
    }
}

/// Owns a parked session until it is asked for, evicted, idle for `limit`, or over. What its agents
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
    limit: Duration,
) {
    let timer = tokio::time::sleep(limit);
    tokio::pin!(timer);
    let busy = live.running.busy().clone();
    // Its window's turn had its time to take the session.
    let mut apart = false;
    // A turn of the CLI's own was interrupted here: when it must have ended.
    let mut ends_by = None;
    loop {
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
            _ = &mut timer, if !busy.is() => break,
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
                    let was = busy.is();
                    running.on_line(line, whose.tip, agents.tools(), false);
                    if was && !busy.is() {
                        if app.live.is_retired(id) {
                            break;
                        }
                        // Idle from now on.
                        timer.as_mut().reset(tokio::time::Instant::now() + limit);
                        app.live.trim(max_live(&app));
                    }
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
        (dir, App::for_test(store))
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
        assert!(Pool::take(&app, 8, &auto).await.is_none());
        let bypass = setup(PermissionMode::Bypass);
        assert!(Pool::take(&app, 7, &bypass).await.is_none());
        assert_eq!(tips(&app), [7], "asking for something else leaves it there");

        let live = Pool::take(&app, 7, &auto).await.expect("it is there");
        assert!(tips(&app).is_empty() && script.open());
        assert!(Pool::take(&app, 7, &auto).await.is_none(), "only once");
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
            let mut asked = std::pin::pin!(Pool::take(&app, reply, &auto));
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

    #[tokio::test]
    async fn the_cap_counts_processes_and_ends_the_least_recently_used() {
        let (_dir, app) = app(&[("max_live_processes", 2)]);
        // 1 and 2 are two sessions of one process.
        let (a, b, c) = (
            parked(&app, 1, 10),
            parked(&app, 2, 10),
            parked(&app, 3, 20),
        );
        assert_eq!(tips(&app), [1, 2, 3], "two processes");
        let d = parked(&app, 4, 30);
        assert_eq!(
            tips(&app),
            [3, 4],
            "a process ends only with all its sessions"
        );
        until(|| !a.open() && !b.open()).await;
        assert!(c.open() && d.open());

        app.live.trim(0);
        until(|| !c.open() && !d.open()).await;
        assert!(tips(&app).is_empty());
    }

    #[tokio::test]
    async fn an_idle_session_ends_after_its_time() {
        let (_dir, app) = app(&[("live_idle_secs", 1)]);
        let script = parked(&app, 1, 1);
        until(|| !script.open()).await;
        until(|| tips(&app).is_empty()).await;
    }

    #[tokio::test]
    async fn a_turn_waits_for_the_session_of_one_that_settles() {
        let (_dir, app) = app(&[]);
        let auto = setup(PermissionMode::Auto);
        let settling = Pool::settling(&app, 5);
        let waits = {
            let (app, auto) = (app.clone(), auto.clone());
            tokio::spawn(async move { Pool::take_wait(&app, 5, 1, &auto).await.is_some() })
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
            tokio::spawn(async move { Pool::take_wait(&app, 6, 1, &auto).await.is_none() })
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
        assert!((Pool::take_wait(&app, tip, branch, &auto).await).is_none());
        assert!(script.open() && tips(&app) == [tip]);
        assert!((Pool::take_wait(&app, tip, chat, &auto).await).is_some());

        let _idle = parked(&app, tip, 1);
        assert!((Pool::take_wait(&app, tip, branch, &auto).await).is_some());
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
        let (_dir, app) = app(&[("max_live_processes", 1), ("live_idle_secs", 60)]);
        let busy = parked(&app, 1, 10);
        busy.says.send(started("a")).unwrap();
        busy.says.send(started("b")).unwrap();
        until(|| app.live.any_busy()).await;

        let idle = parked(&app, 2, 20);
        assert_eq!(tips(&app), [1, 2], "it takes no idle process's place");
        app.live.trim(0);
        assert_eq!(tips(&app), [1]);
        until(|| !idle.open()).await;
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
    async fn the_cap_applies_when_the_last_task_ends() {
        let (_dir, app) = app(&[("max_live_processes", 0)]);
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
                assert!(Pool::take(&app, tip, &auto).await.is_some());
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
        assert!(Pool::take(&app, 1, &auto).await.is_none());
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
            folder::answer(&app, 1, choice, None).unwrap();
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
