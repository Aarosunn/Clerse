use super::*;
use crate::data::store::Store;
use crate::drivers::Folders;
use crate::drivers::event::{Ask, AskId, BackgroundLine, End, FromPhone, TurnEnd};
use crate::drivers::remote::Switches;
use crate::drivers::script::{self, Script};
use crate::features::accounts::Cli;
use crate::features::canvas::Middle;
use crate::features::canvas_chats;
use clerse_protocol::{
    Allow, NodeStatus, PermissionMode, PermissionOutcome, Role, ShellStatus, ToolKind, UsageWindow,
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
        folders: Folders::unread("/p".as_ref()),
        model: None,
        effort: None,
        purpose: Purpose::Chat { mode },
        chat_key: String::new(),
        agent_tools: None,
        figures: false,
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
    Arc::get_mut(&mut app).unwrap().live.memory = Arc::new(|_| HashMap::new());
    (dir, app)
}

const GB: u64 = 1 << 30;

type Sizes = Arc<Mutex<HashMap<u32, u64>>>;

fn sized(settings: &[(&str, u64)], sizes: &[(u32, u64)]) -> (tempfile::TempDir, Arc<App>, Sizes) {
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

async fn a_look_later() {
    tokio::time::sleep(Duration::from_secs(LOOK_SECS + 1)).await;
}

fn live(app: &Arc<App>, session: script::ScriptSession) -> Live {
    Live {
        session: AnySession::Script(Box::new(session)),
        running: Running::new(app, 1),
        agents: TurnAgents::new(1, 1),
        asks: Asks::new(app),
        woken: None,
    }
}

fn parked(app: &Arc<App>, tip: NodeId, pid: u32) -> Script {
    parked_with(app, tip, pid, setup(PermissionMode::Auto))
}

fn parked_with(app: &Arc<App>, tip: NodeId, pid: u32, setup: Setup) -> Script {
    let (session, script) = script::session(pid);
    let whose = Parked {
        tip,
        project_id: 1,
        chat_root: 1,
        setup,
    };
    park(app, whose, live(app, session));
    script
}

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
    script.says.send(DriverEvent::SelfTurn).unwrap();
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
    let new = parked(&app, 3, 10);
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
    until(|| !app.live.rest().kept).await;
}

#[tokio::test(start_paused = true)]
async fn settings_that_cannot_be_read_end_no_session() {
    let mb = |bytes: u64| bytes / 1024 / 1024;
    let size = (DEFAULT_MEMORY_MB + 1) * 1024 * 1024;
    let set = [("live_memory_mb", mb(size) + 1), ("live_idle_secs", 86_400)];
    let (_dir, app, _sizes) = sized(&set, &[(10, size)]);
    let script = parked(&app, 1, 10);
    a_look_later().await;
    app.store.hide_table("settings", true);
    app.live.trim(&app);
    tokio::time::sleep(Duration::from_secs(2 * DEFAULT_IDLE_SECS)).await;
    assert!(script.open());
    app.store.hide_table("settings", false);
    (app.store
        .set_setting("global", "live_memory_mb", &mb(size - 1).into()))
    .unwrap();
    a_look_later().await;
    until(|| !script.open()).await;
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

    let settling = Pool::settling(&app, 6);
    let waits = {
        let app = app.clone();
        tokio::spawn(async move { Pool::take_wait(&app, 6, Some(1), &auto).await.is_none() })
    };
    drop(settling);
    assert!(waits.await.unwrap());
}

fn asks_for(task: &str) -> DriverEvent {
    DriverEvent::Ask(Ask {
        id: AskId::next(),
        tool_id: None,
        agent: Some(task.into()),
        tool: "Bash".into(),
        kind: ToolKind::Command,
        input: serde_json::json!({"command": "ls"}),
        files: vec![],
        moves_to: vec![],
        details: vec![],
        description: None,
        reason: None,
        ask_rule: None,
        allow: Allow::Always,
    })
}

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
    script.says.send(asks_for("a")).unwrap();
    until(|| !app.perms.pending().is_empty()).await;
    let slot = app.claim_turn(Some(chat), 1).unwrap();
    permissions::on_timeout_expired(&app, &app.perms.pending()[0].request_id, i64::MAX);
    until(|| !script.stdin.is_empty()).await;
    assert_eq!(script.stdin.try_recv().unwrap(), "Deny(TimedOut)");
    let stopped = tokio::time::timeout(Duration::from_millis(20), slot.cancel.notified()).await;
    assert!(stopped.is_err());
}

#[tokio::test]
async fn an_agents_ask_after_the_reply_is_answered_on_the_phone() {
    let (_dir, app) = app(&[]);
    let (_chat, tip) = chat(&app);
    let mut script = parked(&app, tip, 1);
    script.says.send(started("a")).unwrap();
    let asks = asks_for("a");
    let DriverEvent::Ask(Ask { id: ask, .. }) = asks else {
        unreachable!()
    };
    script.says.send(asks).unwrap();
    until(|| !app.perms.pending().is_empty()).await;
    script.says.send(DriverEvent::PhoneAnswered(ask)).unwrap();
    until(|| app.perms.pending().is_empty()).await;
    let outcomes = || permissions::decided_in_log(&app).into_iter().map(|d| d.1);
    until(|| outcomes().eq([PermissionOutcome::Unknown])).await;
    assert!(script.stdin.try_recv().is_err(), "nothing is said to it");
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

#[tokio::test]
async fn of_deleted_replies_only_the_sessions_that_rest_end() {
    let (_dir, app) = app(&[]);
    let [other, rests, busy] = [1, 2, 3].map(|tip| parked(&app, tip, tip as u32 * 10));
    busy.says.send(started("a")).unwrap();
    until(|| app.live.any_busy()).await;
    app.live.end_resting(|tip| tip != 1);
    until(|| !rests.open()).await;
    assert_eq!(tips(&app), [1, 3]);
    assert!(other.open() && busy.open());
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
async fn agents_that_do_not_stop_end_with_their_process() {
    let (_dir, app) = app(&[]);
    let mut scripts = vec![];
    let mut heads = vec![];
    for (pid, agents_open) in [(1, true), (2, true), (3, false)] {
        let (head, tip) = chat(&app);
        let (mut session, script) = script::session(pid);
        session.agents_open = agents_open;
        let whose = Parked {
            tip,
            project_id: 1,
            chat_root: head,
            setup: setup(PermissionMode::Auto),
        };
        park(&app, whose, live(&app, session));
        scripts.push(script);
        heads.push(head);
    }
    Pool::stop_agents(&app, heads[0]).unwrap();
    Pool::stop_agents(&app, heads[2]).unwrap();
    until(|| !scripts[0].open()).await;
    assert_eq!(scripts[0].stdin.try_recv().as_deref(), Ok("interrupt"));
    assert!(scripts[1].open() && scripts[2].open());
    assert!(scripts[1].stdin.try_recv().is_err() && scripts[2].stdin.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn a_process_told_to_stop_takes_no_turn_until_that_is_over() {
    let (_dir, app) = app(&[]);
    let auto = setup(PermissionMode::Auto);
    let (head, tip) = chat(&app);
    let (mut session, mut script) = script::session(1);
    session.agents_open = true;
    let whose = Parked {
        tip,
        project_id: 1,
        chat_root: head,
        setup: auto.clone(),
    };
    park(&app, whose, live(&app, session));
    Pool::stop_agents(&app, head).unwrap();
    let next = Pool::take_wait(&app, tip, Some(head), &auto).await;
    assert!(next.is_none(), "the next message starts a process");
    until(|| !script.open()).await;
    assert_eq!(script.stdin.try_recv().as_deref(), Ok("interrupt"));

    let (head, tip) = chat(&app);
    let mut script = parked(&app, tip, 2);
    app.store.refuse_replies();
    script.says.send(DriverEvent::Woken(Woke::Unknown)).unwrap();
    tokio::time::sleep(STORE_AGAIN / 2).await;
    Pool::stop_agents(&app, head).unwrap();
    assert!(Pool::take(&app, tip, true, &auto).await.is_none());
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(script.stdin.try_recv().as_deref(), Ok("interrupt"));
    assert!(Pool::take(&app, tip, true, &auto).await.is_none());
    script.says.send(turn_end()).unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(Pool::take(&app, tip, true, &auto).await.is_some());
}

#[tokio::test(start_paused = true)]
async fn agents_end_when_the_message_that_was_to_get_their_process_is_stopped() {
    let (_dir, app) = app(&[]);
    let auto = setup(PermissionMode::Auto);
    let (head, tip) = chat(&app);
    let (mut session, mut script) = script::session(1);
    session.agents_open = true;
    let whose = Parked {
        tip,
        project_id: 1,
        chat_root: head,
        setup: auto.clone(),
    };
    park(&app, whose, live(&app, session));
    let take = Pool::take_wait(&app, tip, Some(head), &auto);
    let taken = tokio::time::timeout(Duration::ZERO, take).await;
    assert!(taken.is_err(), "it was asked for, and has not come");
    until(|| !script.open()).await;
    assert_eq!(script.stdin.try_recv().as_deref(), Ok("interrupt"));
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_a_reply_settles_reaches_its_agents_before_the_next_message() {
    let (_dir, app) = app(&[]);
    let auto = setup(PermissionMode::Auto);
    let _another = Pool::settling(&app, 99);
    for agents_open in [true, false] {
        let (head, tip) = chat(&app);
        let settling = Pool::settling(&app, tip);
        Pool::stop_agents(&app, head).unwrap();
        let next = {
            let (app, auto) = (app.clone(), auto.clone());
            let taken = async move { Pool::take_wait(&app, tip, Some(head), &auto).await };
            tokio::spawn(async move { taken.await.is_some() })
        };
        tokio::time::sleep(Duration::from_millis(10)).await;
        let (mut session, mut script) = script::session(1);
        session.agents_open = agents_open;
        let whose = Parked {
            tip,
            project_id: 1,
            chat_root: head,
            setup: auto.clone(),
        };
        park(&app, whose, live(&app, session));
        drop(settling);
        assert_eq!(next.await.unwrap(), !agents_open);
        until(|| !script.open()).await;
        let heard = script.stdin.try_recv().ok();
        assert_eq!(heard.as_deref(), agents_open.then_some("interrupt"));
    }
}

#[tokio::test(start_paused = true)]
async fn a_stop_says_when_it_cannot_tell_whose_agents_run_and_stops_those_it_knows() {
    let (dir, app) = app(&[]);
    let mut scripts = vec![];
    let mut chats = vec![];
    for (pid, agents_open) in [(1, true), (2, true), (3, false)] {
        let (head, tip) = chat(&app);
        let (mut session, script) = script::session(pid);
        session.agents_open = agents_open;
        let whose = Parked {
            tip,
            project_id: 1,
            chat_root: head,
            setup: setup(PermissionMode::Auto),
        };
        park(&app, whose, live(&app, session));
        scripts.push(script);
        chats.push((head, tip));
    }
    let db = rusqlite::Connection::open(dir.path().join("pool.db")).unwrap();
    let parent = |of: NodeId, to: &str| {
        let set = format!("UPDATE nodes SET parent_id = {to} WHERE id = {of}");
        db.execute_batch(&set).unwrap();
    };
    db.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON")
        .unwrap();
    let [(first, _), (second, unread), (_, no_agents)] = chats[..] else {
        unreachable!()
    };
    parent(unread, "'x'");
    assert!(Pool::stop_agents(&app, first).is_err());
    until(|| !scripts[0].open()).await;
    assert_eq!(scripts[0].stdin.try_recv().as_deref(), Ok("interrupt"));
    assert!(scripts[1].stdin.try_recv().is_err(), "it can be another's");

    parent(unread, &second.to_string());
    parent(no_agents, "'x'");
    Pool::stop_agents(&app, second).expect("no agents run in the one that cannot be read");
    until(|| !scripts[1].open()).await;
    assert!(scripts[2].open());
}

#[tokio::test(start_paused = true)]
async fn a_report_that_is_due_counts_as_work() {
    let (_dir, app) = app(&[]);
    let (session, script) = script::session(1);
    let due = session.report_due.clone();
    due.store(true, Ordering::SeqCst);
    let whose = Parked {
        tip: 1,
        project_id: 1,
        chat_root: 1,
        setup: setup(PermissionMode::Auto),
    };
    park(&app, whose, live(&app, session));
    until(|| app.work().agents == 1).await;
    due.store(false, Ordering::SeqCst);
    let said = DriverEvent::OwnTurn { cost: None };
    script.says.send(said).unwrap();
    until(|| !app.work().any()).await;
    due.store(true, Ordering::SeqCst);
    script.says.send(started("a")).unwrap();
    until(|| app.work().agents == 1).await;
    drop(script);
    until(|| !app.work().any()).await;
}

#[tokio::test(start_paused = true)]
async fn the_inbox_looks_again_when_a_process_with_a_command_owes_its_turn_no_more() {
    let (_dir, app) = app(&[]);
    let (session, script) = script::session(1);
    let owes = session.owes_turn.clone();
    owes.store(true, Ordering::SeqCst);
    let whose = Parked {
        tip: 1,
        project_id: 1,
        chat_root: 1,
        setup: setup(PermissionMode::Auto),
    };
    park(&app, whose, live(&app, session));
    script.says.send(started("a")).unwrap();
    until(|| app.live.any_busy()).await;
    assert_eq!(app.live.may_tell_by_themselves(), [1]);
    let changed = app.inbox_changed.notified();
    owes.store(false, Ordering::SeqCst);
    let said = DriverEvent::OwnTurn { cost: None };
    script.says.send(said).unwrap();
    changed.await;
    assert!(app.live.may_tell_by_themselves().is_empty());
    assert!(app.live.any_busy(), "its command still runs");
}

#[tokio::test(start_paused = true)]
async fn the_budget_applies_when_the_last_task_ends() {
    let (_dir, app) = app(&[("live_memory_mb", 0)]);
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

#[tokio::test(start_paused = true)]
async fn a_turn_of_the_clis_own_waits_for_the_windows_turn_to_take_its_session() {
    for (takes, stored) in [(true, false), (false, false), (true, true), (false, true)] {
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
        if stored {
            insert(Some(tip), clerse_protocol::Role::User);
        }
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

#[tokio::test(start_paused = true)]
async fn a_turn_of_the_clis_own_is_stored_once_that_works_again() {
    for stopped in [false, true] {
        let (_dir, app) = app(&[]);
        let (message, tip) = chat(&app);
        let (session, mut script) = script::session(1);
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
        let mut events = app.events.subscribe();
        app.store.refuse_replies();
        script.says.send(DriverEvent::Woken(Woke::Unknown)).unwrap();
        script
            .says
            .send(DriverEvent::Text("it is done".into()))
            .unwrap();
        tokio::time::sleep(STORE_AGAIN * 3).await;
        assert!(script.open(), "the report is still in it");
        assert_eq!(tips(&app), [tip]);
        assert_eq!(app.work().agents, 2, "the agent, and the report");
        assert_eq!(app.work().turns, 0);
        let mut told = 0;
        while let Ok((_, e)) = events.try_recv() {
            told += usize::from(matches!(
                &e.event,
                Event::Error {
                    node_id: None,
                    reason: Some(EndReason::NotSaved),
                    ..
                }
            ));
        }
        assert_eq!(told, 1);
        if stopped {
            Pool::stop_agents(&app, message).unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
            assert_eq!(script.stdin.try_recv().as_deref(), Ok("interrupt"));
        }
        app.store.take_replies();
        tokio::time::sleep(STORE_AGAIN * 2).await;
        let nodes = app.store.list_visible_nodes(1).unwrap();
        let woken = nodes.iter().find(|n| n.content.woken);
        assert_eq!(woken.is_none(), stopped);
        if let Some(woken) = woken {
            let reply = nodes
                .iter()
                .find(|n| n.parent_id == Some(woken.id))
                .unwrap();
            assert_eq!(reply.content.text, "it is done");
        }
    }
}

fn from_phone(text: &str) -> DriverEvent {
    DriverEvent::Woken(Woke::Phone(FromPhone {
        ids: vec!["p".into()],
        session: None,
        text: Some(text.into()),
        files: vec![],
    }))
}

fn parked_after(app: &Arc<App>, (message, tip): (NodeId, NodeId)) -> Script {
    let (session, script) = script::session(1);
    let whose = Parked {
        tip,
        project_id: 1,
        chat_root: message,
        setup: setup(PermissionMode::Auto),
    };
    park(app, whose, live(app, session));
    script
}

#[tokio::test(start_paused = true)]
async fn a_stop_of_the_reply_before_does_not_stop_the_answer_to_the_phone() {
    let (_dir, app) = app(&[]);
    let (message, tip) = chat(&app);
    let mut script = parked_after(&app, (message, tip));
    let ours = app.claim_turn(Some(message), 1).unwrap();
    script.says.send(from_phone("Hi")).unwrap();
    let is_held = |p: &Idle| p.agents.load(Ordering::Relaxed);
    until(|| app.live.rest().idle.iter().any(is_held)).await;
    Pool::stop_what_follows(&app, tip).unwrap();
    let from_the_phone = || {
        let nodes = app.store.list_visible_nodes(1).unwrap();
        nodes.into_iter().find(|n| n.content.text == "Hi")
    };
    until(|| from_the_phone().is_some()).await;
    let its = from_the_phone().unwrap();
    assert_eq!((its.parent_id, its.content.woken), (Some(tip), false));
    let answer = DriverEvent::Text("still here".into());
    script.says.send(answer).unwrap();
    until(|| {
        let nodes = app.store.list_visible_nodes(1).unwrap();
        nodes.iter().any(|n| n.content.text == "still here")
    })
    .await;
    assert!(script.stdin.try_recv().is_err(), "it hears no interrupt");
    drop(ours);
}

#[tokio::test(start_paused = true)]
async fn a_message_from_the_phone_to_a_deleted_chat_is_told_without_its_words() {
    let (_dir, app) = app(&[]);
    let (message, tip) = chat(&app);
    let mut script = parked_after(&app, (message, tip));
    let mut events = app.events.subscribe();
    app.store.soft_delete_node(message).unwrap();
    script.says.send(from_phone("secret words")).unwrap();
    let told = async {
        loop {
            if let Event::Error { message, .. } = &events.recv().await.unwrap().1.event {
                break message.clone();
            }
        }
    };
    let told = tokio::time::timeout(Duration::from_secs(5), told).await;
    let told = told.expect("within 5 s");
    assert_eq!(told, PHONE_IS_LEFT);
    assert_eq!(script.stdin.recv().await.as_deref(), Some("interrupt"));
    assert_eq!(app.store.list_visible_nodes(1).unwrap(), []);
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_a_report_is_stored_is_not_forgotten_when_that_fails() {
    let (_dir, app) = app(&[]);
    let (message, tip) = chat(&app);
    let (session, mut script) = script::session(1);
    let whose = Parked {
        tip,
        project_id: 1,
        chat_root: message,
        setup: setup(PermissionMode::Auto),
    };
    let place = own_place(&app, &whose, false).ok().unwrap();
    assert!(app.cancel_turns(Some(message)));
    app.store.refuse_replies();
    let live = live(&app, session);
    tell_own_turn(&app, whose, place, Woke::Unknown, live, true);
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(script.stdin.try_recv().as_deref(), Ok("interrupt"));
    app.store.take_replies();
    tokio::time::sleep(STORE_AGAIN * 2).await;
    let nodes = app.store.list_visible_nodes(1).unwrap();
    assert!(nodes.iter().all(|n| !n.content.woken));
}

#[test]
fn a_stop_reaches_a_report_that_has_its_place_but_no_reply_yet() {
    let (_dir, app) = app(&[]);
    let (message, tip) = chat(&app);
    let whose = Parked {
        tip,
        project_id: 1,
        chat_root: message,
        setup: setup(PermissionMode::Auto),
    };
    let place = own_place(&app, &whose, false).ok().unwrap();
    Pool::stop_what_follows(&app, message).unwrap();
    assert!(!stop_pending(&place.slot.cancel), "it follows another node");
    Pool::stop_what_follows(&app, tip).unwrap();
    assert!(stop_pending(&place.slot.cancel));
}

#[tokio::test(start_paused = true)]
async fn a_process_whose_report_waits_still_takes_a_stop_and_an_answer() {
    let (_dir, app) = app(&[]);
    let (_, tip) = chat(&app);
    let mut script = parked(&app, tip, 1);
    let tool = clerse_protocol::ToolCall {
        id: "call".into(),
        kind: ToolKind::Command,
        input: serde_json::json!({"command": "serve"}),
        ..Default::default()
    };
    let mut reply = app.store.get_node(tip).unwrap().unwrap();
    reply.content.tools = vec![tool];
    app.store.save_node(&reply).unwrap();
    let shell = BackgroundLine::Started {
        task: "b".into(),
        shell: Some(("call".into(), "serve".into())),
    };
    script.says.send(DriverEvent::Background(shell)).unwrap();
    script.says.send(started("a")).unwrap();
    script.says.send(asks_for("a")).unwrap();
    until(|| !app.perms.pending().is_empty()).await;
    app.store.refuse_replies();
    script.says.send(DriverEvent::Woken(Woke::Unknown)).unwrap();
    tokio::time::sleep(STORE_AGAIN * 3 / 2).await;

    let shell = crate::features::shells::list(&app, tip).unwrap()[0].id;
    let stopping = app.clone();
    let _stop = tokio::spawn(async move { crate::features::shells::stop(&stopping, shell).await });
    permissions::on_timeout_expired(&app, &app.perms.pending()[0].request_id, i64::MAX);
    tokio::time::sleep(Duration::from_millis(10)).await;
    let mut heard = vec![
        script.stdin.try_recv().unwrap(),
        script.stdin.try_recv().unwrap(),
    ];
    heard.sort();
    assert_eq!(heard, ["Deny(TimedOut)", "stop b"]);
}

#[tokio::test(start_paused = true)]
async fn a_report_of_a_cli_that_has_ended_outlives_the_next_turn() {
    let (_dir, app) = app(&[]);
    let (message, tip) = chat(&app);
    let Script { says, .. } = parked(&app, tip, 1);
    app.store.refuse_replies();
    says.send(DriverEvent::Woken(Woke::Unknown)).unwrap();
    says.send(DriverEvent::Text("it is done".into())).unwrap();
    says.send(turn_end()).unwrap();
    drop(says);
    tokio::time::sleep(STORE_AGAIN / 2).await;
    app.store.take_replies();
    let slot = app.claim_turn(Some(message), 1).unwrap();
    let wanted = setup(PermissionMode::Auto);
    let taken = Pool::take_wait(&app, tip, Some(message), &wanted).await;
    assert!(taken.is_none());
    tokio::time::sleep(STORE_AGAIN * 2).await;
    drop(slot);
    let nodes = app.store.list_visible_nodes(1).unwrap();
    let woken = nodes.iter().find(|n| n.content.woken).unwrap();
    let reply = nodes.iter().find(|n| n.parent_id == Some(woken.id));
    assert_eq!(reply.unwrap().content.text, "it is done");
}

#[tokio::test]
async fn what_the_user_must_know_of_the_last_reply_is_told_and_kept_there() {
    let (_dir, app) = app(&[]);
    let (_, tip) = chat(&app);
    let mut reply = app.store.get_node(tip).unwrap().unwrap();
    (reply.status, reply.content.error) = (NodeStatus::Error, Some("cancelled".into()));
    app.store.save_node(&reply).unwrap();
    let script = parked(&app, tip, 1);
    let mut events = app.events.subscribe();
    let text = "two others ended too";
    script.says.send(DriverEvent::Notice(text.into())).unwrap();
    let told = async {
        loop {
            let (_, e) = events.recv().await.unwrap();
            if let Event::Error { message, .. } = &e.event {
                return message.clone();
            }
        }
    };
    let told = tokio::time::timeout(Duration::from_secs(5), told).await;
    assert_eq!(told.unwrap(), text);
    let reply = app.store.get_node(tip).unwrap().unwrap();
    assert_eq!(reply.content.error.unwrap(), format!("cancelled. {text}"));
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

#[tokio::test(start_paused = true)]
async fn after_a_no_to_the_folder_a_busy_process_starts_no_turn_of_its_own() {
    use crate::features::folder::{self, Folder};
    use clerse_protocol::{Driver, FolderChoice};
    for (choice, begins) in [(FolderChoice::Yes, true), (FolderChoice::No, false)] {
        let (dir, app) = app(&[]);
        let (_, tip) = chat(&app);
        let folder = Folder::of(&app, dir.path());
        let its = Setup {
            folders: Folders::just(folder.clone()),
            ..setup(PermissionMode::Auto)
        };
        let mut script = parked_with(&app, tip, 1, its);
        script.says.send(started("a")).unwrap();
        script.says.send(started("b")).unwrap();
        until(|| app.live.any_busy()).await;
        folder::answer(&app, 1, &folder, Driver::Claude, choice, None).unwrap();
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

#[tokio::test(start_paused = true)]
async fn a_turn_whose_rights_cannot_be_read_is_interrupted() {
    let auto = || setup(PermissionMode::Auto);
    let with_folder = Setup {
        own_settings: true,
        ..auto()
    };
    let without = Setup {
        own_settings: false,
        ..auto()
    };
    let bypass = Setup {
        own_settings: false,
        ..setup(PermissionMode::Bypass)
    };
    for (setup, hidden, ends) in [
        (bypass.clone(), "settings", true),
        (bypass, "nodes", true),
        (with_folder, "folder_answers", true),
        (without, "nodes", false),
    ] {
        let (_dir, app) = app(&[]);
        let (message, tip) = chat(&app);
        let (session, mut script) = script::session(1);
        let whose = Parked {
            tip,
            project_id: 1,
            chat_root: message,
            setup,
        };
        park(&app, whose, live(&app, session));
        app.store.hide_table(hidden, true);
        script.says.send(DriverEvent::Woken(Woke::Unknown)).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        let heard = script
            .stdin
            .try_recv()
            .is_ok_and(|line| line == "interrupt");
        assert_eq!(heard, ends, "{hidden}");
        app.store.hide_table(hidden, false);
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
        unsent: false,
    })
}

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

#[tokio::test]
async fn a_process_whose_window_cannot_be_read_does_not_stay_behind_a_clear_or_a_new_mode() {
    let (dir, app) = app(&[]);
    let (message, reply) = chat(&app);
    let (_, other) = chat(&app);
    let script = parked(&app, reply, 1);
    let _other = parked(&app, other, 2);
    let db = rusqlite::Connection::open(dir.path().join("pool.db")).unwrap();
    let parent = |of: NodeId, to: &str| {
        db.execute_batch(&format!(
            "PRAGMA ignore_check_constraints = ON; UPDATE nodes SET parent_id = {to} WHERE id = {of}"
        ))
        .unwrap();
    };
    db.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    parent(other, "'x'");
    assert!(app.store.window_head(other).is_err());
    let bypass = || mode::set_mode(&app, message, PermissionMode::Bypass, None);
    assert!(bypass().is_err());
    let mode = mode::get_mode(&app, message).unwrap().mode;
    assert_eq!(mode, PermissionMode::default(), "nothing has changed");
    assert!(crate::features::clear::clear_window(&app, message).is_err());
    assert_eq!(app.store.window_epoch(message).unwrap(), 0);

    parent(other, "NULL");
    bypass().unwrap();
    until(|| !script.open()).await;
}

fn writer(app: &Arc<App>, tip: NodeId) -> (Script, oneshot::Sender<()>) {
    let (mut session, script) = script::session(1);
    let (end, ends) = oneshot::channel();
    session.ends_after = Some(ends);
    let live = live(app, session);
    app.live.writes("s", live.session.life().unwrap());
    let whose = Parked {
        tip,
        project_id: 1,
        chat_root: 1,
        setup: setup(PermissionMode::Auto),
    };
    park(app, whose, live);
    (script, end)
}

#[tokio::test]
async fn only_the_process_of_the_reply_we_go_on_from_is_ended_for_its_session() {
    let (_dir, app) = app(&[]);
    let (branchs, _end) = writer(&app, 6);
    assert!(!app.live.alone("s", |tip| tip == 5).await);
    assert!(branchs.open() && tips(&app) == [6]);
}

#[tokio::test(start_paused = true)]
async fn a_process_that_does_not_end_is_waited_for_a_few_seconds_only() {
    let (_dir, app) = app(&[]);
    let (script, _end) = writer(&app, 5);
    let limit = Duration::from_secs(60);
    let alone = tokio::time::timeout(limit, app.live.alone("s", |tip| tip == 5)).await;
    assert_eq!(alone, Ok(false));
    assert!(script.open() && tips(&app).is_empty());
}

#[tokio::test]
async fn a_process_that_nobody_lets_end_has_no_known_end() {
    let (_dir, app) = app(&[]);
    for lets in [true, false] {
        let (_script, end) = writer(&app, 5);
        if lets {
            end.send(()).unwrap();
        } else {
            drop(end);
        }
        let alone =
            tokio::time::timeout(Duration::from_secs(2), app.live.alone("s", |tip| tip == 5)).await;
        assert_eq!(alone, Ok(lets));
    }
}

#[tokio::test]
async fn a_chat_whose_agents_work_or_ask_after_its_reply_stays_on_the_canvas() {
    let (_dir, app) = app(&[("max_canvas_chats", 2)]);
    let (works, works_tip) = chat(&app);
    let (asks, asks_tip) = chat(&app);
    let (mut session, script) = script::session(1);
    session.agents_open = true;
    let whose = Parked {
        tip: works_tip,
        project_id: 1,
        chat_root: works,
        setup: setup(PermissionMode::Auto),
    };
    park(&app, whose, live(&app, session));
    let asking = parked(&app, asks_tip, 2);
    asking.says.send(asks_for("a")).unwrap();
    until(|| !app.perms.pending().is_empty()).await;

    let with_room = || canvas_chats::with_room(&app, 1, |()| Middle::Stays, || Ok(()));
    let full = with_room().unwrap_err();
    assert_eq!(full.full.unwrap().busy, 2);
    let on: Vec<_> = (canvas_chats::list(&app, 1).unwrap().chats.iter())
        .map(|c| c.chat_id)
        .collect();
    assert_eq!(on, [asks, works]);
    drop((script, asking));
    until(|| with_room().is_ok()).await;
}

#[test]
fn an_answer_ends_the_processes_of_its_folder_before_anybody_hears_it() {
    use crate::features::folder::{self, Folder};
    use clerse_protocol::{Driver, FolderChoice};
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _in_it = runtime.enter();
    let (dir, app) = app(&[]);
    let [one, other, link, hangs] = ["one", "other", "link", "hangs"].map(|n| dir.path().join(n));
    for folder in [&one, &other, &hangs] {
        std::fs::create_dir(folder).unwrap();
    }
    std::os::unix::fs::symlink(&one, &link).unwrap();
    let mut scripts = vec![];
    for (tip, cwd) in [(5, &hangs), (6, &other), (7, &link)] {
        let its = Setup {
            folders: Folders::just(Folder::of(&app, cwd)),
            ..setup(PermissionMode::Auto)
        };
        scripts.push(parked_with(&app, tip, 1, its));
    }
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&other, &link).unwrap();
    let project = app
        .store
        .add_project(one.to_str().unwrap(), "one")
        .unwrap()
        .id;
    let its = Folder::of(&app, &one);

    let (ends, waits) = std::sync::mpsc::channel::<()>();
    let (tell, begun) = std::sync::mpsc::channel();
    let paths = app.folder_paths.clone();
    let slow = std::thread::spawn(move || {
        let limit = Duration::from_secs(60);
        paths.run(&hangs, limit, move |_| {
            tell.send(()).is_ok() && waits.recv().is_ok()
        })
    });
    begun.recv().unwrap();
    let mut events = app.events.subscribe();
    let heard = std::thread::spawn({
        let app = app.clone();
        move || loop {
            let (_, told) = events.blocking_recv().unwrap();
            if matches!(told.event, Event::FolderAnswered(_)) {
                return app
                    .live
                    .list()
                    .iter()
                    .map(|(_, tip, _)| *tip)
                    .collect::<Vec<_>>();
            }
        }
    });
    folder::answer(&app, project, &its, Driver::Claude, FolderChoice::Yes, None).unwrap();
    assert_eq!(heard.join().unwrap(), [5, 6]);
    drop(ends);
    slow.join().unwrap();
}

#[tokio::test]
async fn a_warning_after_a_reply_names_it_in_the_log() {
    let (_dir, app, _sizes) = sized(&[], &[(1, GB)]);
    let script = parked(&app, 7, 1);
    crate::log::take_said();
    let warned = DriverEvent::Warning("Codex warned".into());
    script.says.send(warned).unwrap();
    script.says.send(limits()).unwrap();
    until(|| !app.store.usage_limits().unwrap().is_empty()).await;
    let line = "clerse-daemon: warn: after node 7: Codex warned";
    assert_eq!(crate::log::take_said(), [line]);
}

fn reached(
    app: &Arc<App>,
    tip: NodeId,
    pid: u32,
    state: RemoteControl,
) -> (Script, Remote, Switches) {
    let (mut session, script) = script::session(pid);
    let (remote, switches) = Remote::new();
    remote.set(state);
    session.remote = Some(remote.clone());
    let whose = Parked {
        tip,
        project_id: 1,
        chat_root: 1,
        setup: setup(PermissionMode::Auto),
    };
    park(app, whose, live(app, session));
    (script, remote, switches)
}

async fn passes(time: Duration) {
    tokio::task::yield_now().await;
    tokio::time::advance(time - Duration::from_secs(LOOK_SECS + 1)).await;
    a_look_later().await;
}

fn connected() -> RemoteControl {
    RemoteControl::Connected {
        url: "https://claude.ai/code/session_6".into(),
    }
}

fn lost(for_good: bool) -> RemoteControl {
    RemoteControl::Lost {
        reason: "away".into(),
        for_good,
    }
}

#[tokio::test(start_paused = true)]
async fn remote_control_outlives_the_idle_time_and_gets_a_new_one_once_it_is_off() {
    let hour = Duration::from_secs(DEFAULT_IDLE_SECS);
    for on in [RemoteControl::Connecting, connected(), lost(false)] {
        let (_dir, app) = app(&[]);
        let (script, remote, _switches) = reached(&app, 1, 10, on);
        passes(3 * hour).await;
        assert!(script.open());
        remote.set(RemoteControl::Off);
        passes(hour - Duration::from_secs(1)).await;
        assert!(script.open(), "its hour starts when it is switched off");
        a_look_later().await;
        assert!(!script.open());
    }
}

#[tokio::test(start_paused = true)]
async fn a_process_with_remote_control_off_or_lost_for_good_ends_after_the_idle_time() {
    let failed = RemoteControl::Failed {
        reason: "no".into(),
    };
    for off in [RemoteControl::Off, failed, lost(true)] {
        let (_dir, app) = app(&[]);
        let (script, _remote, _switches) = reached(&app, 1, 10, off);
        passes(Duration::from_secs(DEFAULT_IDLE_SECS + 1)).await;
        assert!(!script.open());
    }
}

#[tokio::test(start_paused = true)]
async fn remote_control_does_not_end_for_room_and_the_others_still_do() {
    let (_dir, app, _) = sized(&[], &[(10, 6 * GB), (20, 3 * GB), (30, 3 * GB)]);
    let (script, remote, _switches) = reached(&app, 1, 10, connected());
    let older = parked(&app, 2, 20);
    let newer = parked(&app, 3, 30);
    a_look_later().await;
    assert!(script.open() && !older.open() && newer.open());
    remote.set(RemoteControl::Off);
    until(|| !newer.open()).await;
    a_look_later().await;
    assert!(!script.open());
}

#[tokio::test]
async fn another_window_does_not_take_a_process_with_remote_control_on() {
    let (_dir, app) = app(&[]);
    let auto = setup(PermissionMode::Auto);
    let (_script, remote, _switches) = reached(&app, 7, 10, connected());
    assert!(Pool::take(&app, 7, false, &auto).await.is_none());
    remote.set(RemoteControl::Off);
    assert!(Pool::take(&app, 7, false, &auto).await.is_some());

    let (_script, _remote, _switches) = reached(&app, 8, 11, connected());
    assert!(
        Pool::take(&app, 8, true, &auto).await.is_some(),
        "its own does"
    );
}
