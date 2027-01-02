use super::*;
use crate::control::permissions;
use crate::data::store::{Starts, now_ms};
use crate::drivers::event::{AgentLine, ToolEnd, ToolStart};
use crate::drivers::event::{Ask, FromPhone, TurnEnd};
use crate::drivers::event::{AskId, BackgroundLine, SubagentToolUseLine};
use crate::drivers::script;
use crate::drivers::{Folders, Purpose};
use crate::execution::start::{own_place, start_own_turn};
use crate::features::accounts::Cli;
use crate::features::agent_tools;
use crate::features::chat::{ChatPatch, update_chat};
use crate::features::folder::Folder;
use crate::features::quiet::{self, tests::move_clock};
use clerse_protocol::{Allow, Decision, Driver, NodeContent, Role, ShellStatus, ToolStop};
use clerse_protocol::{Author, ItemState};
use clerse_protocol::{PermissionOutcome, ToolKind};
use std::path::PathBuf;
use std::time::Duration;

#[test]
fn a_stop_asked_while_the_first_try_ended_skips_the_resume_retry() {
    let n = Notify::new();
    assert!(!stop_pending(&n), "no stop: the retry runs");
    n.notify_one();
    assert!(
        stop_pending(&n),
        "a stop asked meanwhile ends the turn instead"
    );
    assert!(!stop_pending(&n), "the stop is taken once");
}

fn new_turn() -> (tempfile::TempDir, Arc<App>, Turn) {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::data::store::Store::open(&dir.path().join("clerse.db")).unwrap();
    let proj = store
        .add_project(dir.path().to_str().unwrap(), "demo")
        .unwrap();
    let app = App::for_test(store);
    let root = app
        .store
        .insert_node(
            proj.id,
            None,
            Role::User,
            NodeStatus::Done,
            NodeContent::default(),
        )
        .unwrap();
    let asst = app
        .store
        .insert_node(
            proj.id,
            Some(root.id),
            Role::Assistant,
            NodeStatus::Streaming,
            NodeContent::default(),
        )
        .unwrap();
    let turn = Turn {
        cost_base: Some(0.0),
        plan_note: None,
        setup: Setup {
            cli: Cli {
                account: 1,
                driver: Default::default(),
                bin: PathBuf::from("claude"),
                config_dir: None,
            },
            folders: Folders::just(Folder::of(&app, proj.path.as_ref())),
            model: None,
            effort: None,
            purpose: Purpose::Chat {
                mode: Default::default(),
            },
            chat_key: String::new(),
            agent_tools: None,
            figures: false,
            own_settings: true,
        },
        mode: Default::default(),
        reuse: None,
        own_cost: 0.0,
        settling: None,
        resume_at: None,
        asks: Asks::new(&app),
        running: Running::new(&app, proj.id),
        ctx_deadline: None,
        retry: None,
        resume_miss: false,
        early: HashMap::new(),
        agents: TurnAgents::new(proj.id, asst.id),
        calls: None,
        spawned: None,
        changes: None,
        found: None,
        worked_in: Default::default(),
        app: app.clone(),
        project_id: proj.id,
        chat_root: root.id,
        node: asst,
        slot: None,
        cancel: Arc::new(Notify::new()),
    };
    (dir, app, turn)
}

#[tokio::test]
async fn a_yes_that_was_not_said_leaves_the_call() {
    let (_dir, app, mut turn) = new_turn();
    turn.handle(DriverEvent::ToolStart(ToolStart {
        id: "e".into(),
        name: "edit".into(),
        kind: ToolKind::Edit,
        input: Default::default(),
    }));
    let ask = |turn: &mut Turn| {
        let id = AskId::next();
        turn.handle(DriverEvent::Ask(Ask {
            id,
            tool_id: Some("e".into()),
            agent: None,
            tool: "edit".into(),
            kind: ToolKind::Edit,
            input: Default::default(),
            files: vec![],
            moves_to: vec![],
            details: vec![],
            description: None,
            reason: None,
            ask_rule: None,
            allow: Allow::Always,
        }));
        id
    };
    let not_said = |turn: &mut Turn, ask, told_no| {
        let why = "why".to_owned();
        turn.handle(DriverEvent::YesNotSaid { ask, told_no, why });
        let tool = &turn.node.content.tools[0];
        tool.permission.as_ref().unwrap().outcome
    };
    let first = ask(&mut turn);
    assert_eq!(
        not_said(&mut turn, first, false),
        PermissionOutcome::Cancelled
    );
    let second = ask(&mut turn);
    assert_eq!(not_said(&mut turn, first, true), PermissionOutcome::Pending);
    assert_eq!(not_said(&mut turn, second, true), PermissionOutcome::Denied);
    assert_eq!(app.perms.pending().len(), 2);

    let third = ask(&mut turn);
    let id = format!("{}:{third}", turn.node.id);
    permissions::respond(&app, &id, Decision::Allow, None, None).unwrap();
    turn.settle_permissions("turn ended");
    let tool = &turn.node.content.tools[0];
    let outcome = tool.permission.as_ref().unwrap().outcome;
    assert_eq!(outcome, PermissionOutcome::Cancelled);
    let decided = permissions::decided_in_log(&app);
    let yes = |(_, o): &(String, PermissionOutcome)| *o == PermissionOutcome::Allowed;
    assert!(!decided.iter().any(yes), "{decided:?}");
}

#[tokio::test]
async fn subagent_can_use_tool_is_not_parked_in_early_and_settle_clears_early() {
    let (_dir, app, mut turn) = new_turn();

    turn.handle(DriverEvent::Agent(AgentLine::ToolUse(Box::new(
        SubagentToolUseLine {
            parent_tool_use_id: "toolu_agent_1".into(),
            tool_use_id: "toolu_sub_1".into(),
            name: "Bash".into(),
            kind: ToolKind::Command,
            input: serde_json::json!({"command": "ls"}),
            model: None,
            agent_id: None,
            subagent_type: None,
            task_description: None,
        },
    ))));
    turn.handle(DriverEvent::Ask(Ask {
        id: AskId::next(),
        tool_id: Some("toolu_sub_1".into()),
        agent: None,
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
    }));
    assert!(
        !turn.early.contains_key("toolu_sub_1"),
        "subagent tool must not be parked in early: {:?}",
        turn.early
    );
    assert!(
        app.perms
            .pending()
            .iter()
            .any(|r| { r.tool_use_id.as_deref() == Some("toolu_sub_1") && r.agent_id.is_some() }),
        "permission bridge must still receive the subagent request, and which agent asks"
    );

    turn.handle(DriverEvent::Ask(Ask {
        id: AskId::next(),
        tool_id: Some("toolu_sub_2".into()),
        agent: None,
        tool: "Bash".into(),
        kind: ToolKind::Command,
        input: serde_json::json!({"command": "pwd"}),
        files: vec![],
        moves_to: vec![],
        details: vec![],
        description: None,
        reason: None,
        ask_rule: None,
        allow: Allow::Always,
    }));
    turn.handle(DriverEvent::Agent(AgentLine::ToolUse(Box::new(
        SubagentToolUseLine {
            parent_tool_use_id: "toolu_agent_1".into(),
            tool_use_id: "toolu_sub_2".into(),
            name: "Bash".into(),
            kind: ToolKind::Command,
            input: serde_json::json!({"command": "pwd"}),
            model: None,
            agent_id: None,
            subagent_type: None,
            task_description: None,
        },
    ))));
    assert!(
        !turn.early.contains_key("toolu_sub_2"),
        "subagent tool should be evicted from early: {:?}",
        turn.early
    );
    assert!(
        app.perms
            .pending()
            .iter()
            .any(|r| r.tool_use_id.as_deref() == Some("toolu_sub_2")),
        "permission bridge must still hold the subagent request after eviction from early"
    );

    let agent = (app.perms.pending().iter())
        .find_map(|r| r.agent_id)
        .unwrap();
    let asked = |app: &App| -> Vec<_> {
        let run = crate::features::agents::nodes(app, agent)
            .unwrap()
            .remove(1);
        (run.content.tools.iter())
            .map(|t| t.permission.as_ref().map(|p| p.outcome))
            .collect()
    };
    assert_eq!(asked(&app), [Some(PermissionOutcome::Pending); 2]);
    turn.apply_permission(PermUpdate {
        tool_use_id: "toolu_sub_1".into(),
        outcome: PermissionOutcome::Allowed,
        resolved_at: now_ms(),
        message: None,
        answers: None,
    });
    assert_eq!(asked(&app)[0], Some(PermissionOutcome::Allowed));

    turn.early.insert("toolu_orphan".into(), (100, None));
    turn.settle_permissions("turn ended");
    assert!(turn.early.is_empty());
}

fn prompt() -> Prompt {
    Prompt {
        text: PromptText::own("hi"),
        attachments: vec![],
    }
}

fn completed(context_follows: bool) -> DriverEvent {
    DriverEvent::TurnEnd(TurnEnd {
        end: End::Completed,
        text: "done".into(),
        session_id: None,
        usage: serde_json::Value::Null,
        denied: 0,
        cost_turn: None,
        cost_session: None,
        context_follows,
        unsent: false,
    })
}

fn from_phone(text: &str) -> Woke {
    Woke::Phone(FromPhone {
        ids: vec!["p".into()],
        session: None,
        text: Some(text.into()),
        files: vec![],
    })
}

#[tokio::test]
async fn a_message_from_the_phone_that_comes_with_ours_stands_quoted_before_its_answer() {
    for before_we_took_it in [true, false] {
        let (_dir, app, mut turn) = new_turn();
        let (session, script) = script::session(1);
        let mut live = parked(&turn, session);
        match before_we_took_it {
            true => live.woken = Some(from_phone("Hi\nthere")),
            false => (script
                .says
                .send(DriverEvent::Woken(from_phone("Hi\nthere"))))
            .unwrap(),
        }
        for said in [
            DriverEvent::TextStart,
            DriverEvent::Text("To the phone".into()),
            DriverEvent::BlockEnd,
            DriverEvent::OwnTurn { cost: None },
            DriverEvent::TextStart,
            DriverEvent::Text("To us".into()),
            DriverEvent::BlockEnd,
            completed(false),
        ] {
            script.says.send(said).unwrap();
        }
        turn.run_once(Some(live), &Origin::New, &prompt()).await;
        let text = "> From your phone:\n> Hi\n> there\n\nTo the phone\n\nTo us";
        let stored = app.store.get_node(turn.node.id).unwrap().unwrap();
        assert_eq!(stored.content.text, text);
        assert_eq!(stored.status, NodeStatus::Done);
    }
}

fn bash_ask() -> DriverEvent {
    DriverEvent::Ask(Ask {
        id: AskId::next(),
        tool_id: Some("t1".into()),
        agent: None,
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

fn parked(turn: &Turn, session: script::ScriptSession) -> Live {
    Live {
        session: AnySession::Script(Box::new(session)),
        running: Running::new(&turn.app, turn.project_id),
        agents: TurnAgents::new(1, 1),
        asks: Asks::new(&turn.app),
        woken: None,
    }
}

fn asking() -> (script::ScriptSession, script::Script) {
    asking_with(bash_ask())
}

fn asking_with(ask: DriverEvent) -> (script::ScriptSession, script::Script) {
    let (session, script) = script::session(1);
    script.says.send(bash_call()).unwrap();
    script.says.send(ask).unwrap();
    (session, script)
}

fn bash_call() -> DriverEvent {
    DriverEvent::ToolStart(ToolStart {
        id: "t1".into(),
        name: "Bash".into(),
        kind: ToolKind::Command,
        input: serde_json::json!({"command": "ls"}),
    })
}

#[tokio::test]
async fn only_the_bridge_answers_an_ask_and_its_outcome_is_on_the_node_first() {
    for by_rule in [false, true] {
        let (_dir, app, mut turn) = new_turn();
        let (session, mut script) = asking();
        if by_rule {
            (app.store)
                .add_allow_rule(
                    turn.project_id,
                    Driver::Claude,
                    "Bash",
                    ToolKind::Command,
                    1,
                )
                .unwrap();
        }
        let node_id = turn.node.id;
        let user = async {
            if !by_rule {
                while app.perms.pending().is_empty() {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
                assert!(script.stdin.try_recv().is_err(), "nobody has answered yet");
                let id = app.perms.pending()[0].request_id.clone();
                permissions::respond(&app, &id, Decision::Allow, None, None).unwrap();
            } else {
                assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
            }
            let said = script.stdin.recv().await;
            assert_eq!(said.as_deref(), Some("Allow { input: None }"));
            let node = app.store.get_node(node_id).unwrap().unwrap();
            let outcome = node.content.tools[0].permission.as_ref().unwrap().outcome;
            assert_eq!(outcome, PermissionOutcome::Allowed);
            script.says.send(completed(false)).unwrap();
        };
        let (idle, prompt) = (parked(&turn, session), prompt());
        tokio::join!(turn.run_once(Some(idle), &Origin::New, &prompt), user);
        assert_eq!(turn.node.status, NodeStatus::Done);
    }
}

#[tokio::test]
async fn a_yes_that_was_not_said_is_corrected_after_the_turn_too() {
    let (not_said, by_phone) = (PermissionOutcome::Denied, PermissionOutcome::Unknown);
    for corrected in [not_said, by_phone] {
        let (_dir, app, mut turn) = new_turn();
        let bash = bash_ask();
        let DriverEvent::Ask(Ask { id: ask, .. }) = bash else {
            unreachable!()
        };
        let (session, script) = asking_with(bash);
        let node_id = turn.node.id;
        let outcome = || {
            let node = app.store.get_node(node_id).unwrap().unwrap();
            (node.content.tools.first()?.permission.as_ref()).map(|p| p.outcome)
        };
        let user = async {
            let id = open_request(&app).await;
            permissions::respond(&app, &id, Decision::Allow, None, None).unwrap();
            while outcome() != Some(PermissionOutcome::Allowed) {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            script.says.send(completed(false)).unwrap();
        };
        let (idle, prompt) = (parked(&turn, session), prompt());
        tokio::join!(turn.run_once(Some(idle), &Origin::New, &prompt), user);
        assert_eq!(app.live.list().len(), 1);
        let (told_no, why) = (true, "why".into());
        let late = match corrected {
            PermissionOutcome::Unknown => DriverEvent::PhoneAnswered(ask),
            _ => DriverEvent::YesNotSaid { ask, told_no, why },
        };
        script.says.send(late).unwrap();
        while outcome() != Some(corrected) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let decided = permissions::decided_in_log(&app);
        assert_eq!(decided.len(), 1);
        assert_eq!(decided[0].1, corrected);
    }
}

#[tokio::test]
async fn an_answer_on_the_phone_counts_in_the_turn_and_when_its_process_is_killed() {
    for is_killed in [false, true] {
        let (_dir, app, mut turn) = new_turn();
        let bash = bash_ask();
        let DriverEvent::Ask(Ask { id: ask, .. }) = bash else {
            unreachable!()
        };
        turn.handle(bash_call());
        turn.handle(bash);
        if is_killed {
            let (session, script) = script::session(1);
            let mut session = AnySession::Script(Box::new(session));
            script.says.send(DriverEvent::PhoneAnswered(ask)).unwrap();
            session.kill();
            turn.settle_permissions("turn cancelled");
            turn.ended(&mut session).await;
        } else {
            turn.handle(DriverEvent::PhoneAnswered(ask));
        }
        assert_eq!(app.perms.pending(), []);
        let permission = turn.node.content.tools[0].permission.as_ref();
        assert_eq!(permission.unwrap().outcome, PermissionOutcome::Unknown);
    }
}

fn deny_and_stop(app: &App) {
    let stop = serde_json::json!("stop");
    (app.store)
        .set_setting("global", permissions::ON_TIMEOUT_KEY, &stop)
        .unwrap();
}

async fn open_request(app: &App) -> String {
    while app.perms.pending().is_empty() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    app.perms.pending()[0].request_id.clone()
}

#[tokio::test]
async fn deny_and_stop_stops_the_turn_only_while_no_agent_works() {
    for agent in ["none", "in the turn", "known to the driver", "of ours"] {
        let (_dir, app, mut turn) = new_turn();
        deny_and_stop(&app);
        let slot = app.claim_turn(Some(turn.chat_root), 1).unwrap();
        slot.writes(turn.node.id);
        slot.starts_agents();
        let _ours = (agent == "of ours").then(|| {
            app.claim_agent(
                turn.node.id,
                crate::execution::start::agent_limits(&app).unwrap(),
            )
            .unwrap()
        });
        turn.cancel = slot.cancel.clone();
        turn.slot = Some(slot);
        let (mut session, mut script) = script::session(1);
        session.deaf_while_it_asks = false;
        session.agents_open = agent == "known to the driver";
        script.says.send(started("a shell is no agent")).unwrap();
        if agent == "in the turn" {
            let task = ToolStart {
                id: "toolu_agent".into(),
                name: "Agent".into(),
                kind: ToolKind::Agent,
                input: serde_json::json!({"description": "d", "prompt": "p"}),
            };
            script.says.send(DriverEvent::ToolStart(task)).unwrap();
        }
        script.says.send(bash_call()).unwrap();
        script.says.send(bash_ask()).unwrap();
        let user = async {
            permissions::on_timeout_expired(&app, &open_request(&app).await, i64::MAX);
            assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
            let (heard, end) = match agent {
                "none" => ("interrupt", ended(End::Interrupted)),
                _ => ("Deny(TimedOut)", completed(false)),
            };
            assert_eq!(script.stdin.recv().await.as_deref(), Some(heard), "{agent}");
            script.says.send(end).unwrap();
        };
        let (idle, prompt) = (parked(&turn, session), prompt());
        tokio::join!(turn.run_once(Some(idle), &Origin::New, &prompt), user);
        let tool = turn.node.content.tools.iter().find(|t| t.id == "t1");
        let outcome = tool.unwrap().permission.as_ref().unwrap().outcome;
        assert_eq!(outcome, PermissionOutcome::TimedOut);
        let status = match agent {
            "none" => NodeStatus::Error,
            _ => NodeStatus::Done,
        };
        assert_eq!(turn.node.status, status, "{agent}");
        assert_eq!(app.live.list().len(), 1);
        assert!(script.stdin.is_empty(), "nothing more");
    }
}

#[tokio::test]
async fn deny_and_stop_needs_no_window_to_stop_its_own_turn() {
    let (dir, app, mut turn) = new_turn();
    let db = rusqlite::Connection::open(dir.path().join("clerse.db")).unwrap();
    let unread = format!(
        "UPDATE nodes SET parent_id = 'x' WHERE id = {}",
        turn.node.id
    );
    db.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON")
        .unwrap();
    db.execute_batch(&unread).unwrap();
    let slot = app.claim_turn(None, 1).unwrap();
    slot.writes(turn.node.id);
    assert_eq!(slot.window(), None);
    turn.cancel = slot.cancel.clone();
    turn.slot = Some(slot);
    let (session, _script) = script::session(1);
    assert!(turn.stops_at_deadline(&AnySession::Script(Box::new(session))));
    assert!(stop_pending(&turn.cancel));
}

#[tokio::test]
async fn a_late_deny_and_stop_stops_no_later_reply() {
    let (_dir, app, mut turn) = new_turn();
    deny_and_stop(&app);
    let slot = app.claim_turn(Some(turn.chat_root), 1).unwrap();
    slot.writes(turn.node.id);
    turn.cancel = slot.cancel.clone();
    turn.slot = Some(slot);
    let (mut session, mut script) = script::session(1);
    session.deaf_while_it_asks = false;
    script.says.send(bash_ask()).unwrap();
    let mut idle = parked(&turn, session);
    let Ok(DriverEvent::Ask(ask)) = idle.session.next().await else {
        panic!("it asks");
    };
    let ask = permissions::Ask::new(ask, Driver::Claude, Default::default(), None);
    let before = turn.chat_root;
    idle.asks.ask(turn.project_id, before, ask);
    let user = async {
        assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
        permissions::on_timeout_expired(&app, &open_request(&app).await, i64::MAX);
        let heard = script.stdin.recv().await;
        assert_eq!(heard.as_deref(), Some("Deny(TimedOut)"));
        script.says.send(completed(false)).unwrap();
    };
    let prompt = prompt();
    tokio::join!(turn.run_once(Some(idle), &Origin::New, &prompt), user);
    assert_eq!(turn.node.status, NodeStatus::Done);
}

#[tokio::test]
async fn a_question_keeps_the_answers_that_its_cli_heard() {
    let (_dir, app, mut turn) = new_turn();
    let asked = serde_json::json!({"questions": [{"question": "Example?"}, {"question": "Mode?"}]});
    turn.handle(DriverEvent::ToolStart(ToolStart {
        id: "t1".into(),
        name: "question".into(),
        kind: ToolKind::Question,
        input: asked.clone(),
    }));
    let DriverEvent::Ask(ask) = bash_ask() else {
        unreachable!()
    };
    let id = ask.id;
    turn.handle(DriverEvent::Ask(Ask {
        kind: ToolKind::Question,
        allow: Allow::Once,
        input: asked.clone(),
        ..ask
    }));
    let mut said = asked.clone();
    said["answers"] =
        serde_json::json!({"Example?": r#"use "Mode?"="fast""#, "Mode?": ["slow", "a, b"]});
    let request = open_request(&app).await;
    permissions::respond(&app, &request, Decision::Allow, Some(said.clone()), None).unwrap();
    let update = turn.asks.decided().await.update;
    turn.apply_permission(update.unwrap());
    let stored = || {
        let node = app.store.get_node(turn.node.id).unwrap().unwrap();
        node.content.tools[0].input.clone()
    };
    assert_eq!(stored(), said);
    let (told_no, why) = (true, "why".into());
    turn.handle(DriverEvent::YesNotSaid {
        ask: id,
        told_no,
        why,
    });
    let node = app.store.get_node(turn.node.id).unwrap().unwrap();
    assert_eq!(node.content.tools[0].input, asked);
}

#[tokio::test]
async fn answers_given_and_taken_back_are_told_at_once_in_an_agents_chat_too() {
    let asked = serde_json::json!({"questions": [{"question": "Which DB?"}]});
    for of_agent in [false, true] {
        let (_dir, app, mut turn) = new_turn();
        let (id, name) = ("t1".to_string(), "question".to_string());
        let (kind, input) = (ToolKind::Question, asked.clone());
        turn.handle(match of_agent {
            false => DriverEvent::ToolStart(ToolStart {
                id,
                name,
                kind,
                input,
            }),
            true => DriverEvent::Agent(AgentLine::ToolUse(Box::new(SubagentToolUseLine {
                parent_tool_use_id: "a1".into(),
                tool_use_id: id,
                name,
                kind,
                input,
                model: None,
                agent_id: None,
                subagent_type: None,
                task_description: None,
            }))),
        });
        let DriverEvent::Ask(ask) = bash_ask() else {
            unreachable!()
        };
        turn.handle(DriverEvent::Ask(Ask {
            kind: ToolKind::Question,
            input: asked.clone(),
            ..ask
        }));
        let mut events = app.events.subscribe();
        for answers in [Some(serde_json::json!({"Which DB?": "SQLite"})), None] {
            turn.apply_permission(PermUpdate {
                tool_use_id: "t1".into(),
                outcome: PermissionOutcome::Allowed,
                resolved_at: now_ms(),
                message: None,
                answers: answers.clone(),
            });
            let mut told = vec![];
            while let Ok((_, msg)) = events.try_recv() {
                if let Event::NodeUpdated { node } = &msg.event {
                    let now = node.content.tools[0].input.get("answers").cloned();
                    told.push((msg.from_agent.is_some(), now));
                }
            }
            assert_eq!(told, [(of_agent, answers)]);
        }
    }
}

#[tokio::test]
async fn an_agents_task_and_the_end_of_its_reply_ask_for_the_disk() {
    let (_dir, app, turn) = new_turn();
    let asked = || stop_pending(app.store.to_disk());
    let mut agents = TurnAgents::new(turn.project_id, turn.node.id);
    let input = serde_json::json!({"description": "look"});
    let agent = agents.on_spawn("a", &input, 1).unwrap();
    agents.publish(&app, Some(agent.clone()));
    assert!(asked(), "its task");
    agents.settle(&app, AgentStatus::Done);
    assert!(asked(), "its end");
    assert!(!asked());
    let text = NodeContent::default;
    (app.store).insert_agent(&agent, text(), text()).unwrap();
    assert!(asked(), "the task of one that the daemon runs");
}

#[tokio::test]
async fn a_process_from_before_an_answer_about_the_folder_takes_no_next_turn() {
    for answered in [false, true] {
        let (_dir, app, mut turn) = new_turn();
        let elsewhere = tempfile::tempdir().unwrap();
        let other = elsewhere.path().to_str().unwrap();
        let other = app.store.add_project(other, "other").unwrap().id;
        let (project, folder) = match answered {
            true => (other, turn.setup.cwd()),
            false => (turn.project_id, elsewhere.path()),
        };
        let folder = Folder::of(&app, folder);
        let yes = clerse_protocol::FolderChoice::Yes;
        folder::answer(&app, project, &folder, Driver::Claude, yes, None).unwrap();
        turn.node.created_at = crate::data::store::now_ms() + 1000;
        let (session, script) = script::session(1);
        script.says.send(completed(false)).unwrap();
        let idle = Some(parked(&turn, session));
        turn.run_once(idle, &Origin::New, &prompt()).await;
        assert_eq!(turn.node.status, NodeStatus::Done);
        assert_eq!(app.live.list().is_empty(), answered);
    }
}

async fn within(limit: Duration, is: impl Fn() -> bool) -> bool {
    let until = async {
        let mut look = tokio::time::interval(Duration::from_millis(5));
        while !is() {
            look.tick().await;
        }
    };
    tokio::time::timeout(limit, until).await.is_ok()
}

fn cli_that_notes_its_start(dir: &std::path::Path) -> (PathBuf, PathBuf) {
    let (bin, started) = (dir.join("claude.sh"), dir.join("started"));
    install_cli(&bin, &started);
    (bin, started)
}

fn install_cli(bin: &std::path::Path, started: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let script = format!("#!/bin/sh\necho \"$@\" > '{}'\n", started.display());
    std::fs::write(bin, script).unwrap();
    std::fs::set_permissions(bin, std::fs::Permissions::from_mode(0o755)).unwrap();
}

async fn waits_to_start(app: &App, reply: NodeId) -> bool {
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
    let reply = app.store.get_node(reply).unwrap().unwrap();
    reply.status == NodeStatus::Streaming
}

fn answered_in_s(app: &App, project: i64, after: Option<NodeId>) -> NodeId {
    let add = |parent, role| {
        let (done, content) = (NodeStatus::Done, NodeContent::default());
        (app.store.insert_node(project, parent, role, done, content)).unwrap()
    };
    let message = add(after, Role::User);
    let mut reply = add(Some(message.id), Role::Assistant);
    reply.claude_session_id = Some("s".into());
    app.store.save_node(&reply).unwrap();
    reply.id
}

#[tokio::test]
async fn a_new_process_waits_for_a_reply_that_settles_and_goes_on_in_its_session() {
    let (dir, app, mut turn) = new_turn();
    let (bin, started) = (dir.path().join("claude.sh"), dir.path().join("started"));
    turn.setup.cli.bin = bin.clone();
    let after = answered_in_s(&app, turn.project_id, None);
    answers_after(&app, &mut turn, after);
    let settling = pool::Pool::settling(&app, after);
    let (session, old) = script::session(1);
    let life = drivers::Session::life(&session).unwrap().clone();
    app.live.writes("s", &life);
    let whose = Parked {
        tip: after,
        project_id: turn.project_id,
        chat_root: turn.chat_root,
        setup: turn.setup.clone(),
    };
    let live = parked(&turn, session);
    let planned = planned_after(after);
    let (said, id) = (prompt(), turn.node.id);
    let settles = async {
        let waits = waits_to_start(&app, id).await;
        assert!(waits && old.open(), "the reply has not settled yet");
        install_cli(&bin, &started);
        pool::park(&app, whose, live);
        drop(settling);
    };
    tokio::join!(turn.run_once(None, &planned, &said), settles);
    let argv = std::fs::read_to_string(&started).unwrap();
    assert!(argv.contains("--resume s"), "{argv}");
    assert!(!argv.contains("--fork-session"), "{argv}");
    assert!(!old.open());
}

fn answers_after(app: &App, turn: &mut Turn, after: NodeId) {
    let add = |parent, role, status| {
        let content = NodeContent::default();
        (app.store
            .insert_node(turn.project_id, Some(parent), role, status, content))
        .unwrap()
    };
    let message = add(after, Role::User, NodeStatus::Done).id;
    turn.node = add(message, Role::Assistant, NodeStatus::Streaming);
}

fn planned_after(after: NodeId) -> Origin {
    Origin::Continue {
        session_id: "s".into(),
        at: Some("u".into()),
        after,
        total_anew: false,
    }
}

fn park_writer(app: &Arc<App>, turn: &Turn, tip: NodeId, session: script::ScriptSession) {
    let life = drivers::Session::life(&session).unwrap().clone();
    app.live.writes("s", &life);
    let whose = Parked {
        tip,
        project_id: turn.project_id,
        chat_root: turn.chat_root,
        setup: turn.setup.clone(),
    };
    pool::park(app, whose, parked(turn, session));
}

#[tokio::test]
async fn a_message_that_gets_a_copy_leaves_the_process_of_the_branch_alone() {
    for while_the_reply_settles in [false, true] {
        let (dir, app, mut turn) = new_turn();
        let started;
        (turn.setup.cli.bin, started) = cli_that_notes_its_start(dir.path());
        let after = answered_in_s(&app, turn.project_id, None);
        answers_after(&app, &mut turn, after);
        let settling = pool::Pool::settling(&app, after);
        let (session, branchs) = script::session(1);
        let of_branch = answered_in_s(&app, turn.project_id, Some(after));
        let is_in = |session: &str| {
            let mut reply = app.store.get_node(of_branch).unwrap().unwrap();
            reply.claude_session_id = Some(session.into());
            app.store.save_node(&reply).unwrap();
        };
        is_in(if while_the_reply_settles {
            "other"
        } else {
            "s"
        });
        park_writer(&app, &turn, of_branch, session);
        let planned = planned_after(after);
        let said = prompt();
        let goes_on_elsewhere = async {
            tokio::task::yield_now().await;
            is_in("s");
            drop(settling);
        };
        tokio::join!(turn.run_once(None, &planned, &said), goes_on_elsewhere);
        let argv = std::fs::read_to_string(started).unwrap();
        assert!(argv.contains("--fork-session"), "{argv}");
        assert!(branchs.open(), "the branch's process was ended for nothing");
        assert!(app.live.list().iter().any(|(_, tip, _)| *tip == of_branch));
    }
}

#[tokio::test]
async fn a_message_gets_a_copy_when_its_session_went_on_while_the_old_process_ended() {
    let (dir, app, mut turn) = new_turn();
    let started;
    (turn.setup.cli.bin, started) = cli_that_notes_its_start(dir.path());
    let project = turn.project_id;
    let after = answered_in_s(&app, project, None);
    answers_after(&app, &mut turn, after);
    let (mut session, old) = script::session(1);
    let (end, ends) = tokio::sync::oneshot::channel();
    session.ends_after = Some(ends);
    park_writer(&app, &turn, after, session);
    let planned = planned_after(after);
    let said = prompt();
    let goes_on = async {
        assert!(within(Duration::from_secs(5), || old.says.is_closed()).await);
        answered_in_s(&app, project, Some(after));
        end.send(()).unwrap();
    };
    tokio::join!(turn.run_once(None, &planned, &said), goes_on);
    let argv = std::fs::read_to_string(started).unwrap();
    assert!(argv.contains("--fork-session"), "{argv}");
}

#[tokio::test]
async fn a_message_after_a_stop_goes_as_text_when_its_session_went_on_elsewhere() {
    let (dir, app, mut turn) = new_turn();
    let started;
    (turn.setup.cli.bin, started) = cli_that_notes_its_start(dir.path());
    let after = answered_in_s(&app, turn.project_id, None);
    answers_after(&app, &mut turn, after);
    answered_in_s(&app, turn.project_id, Some(after));
    let planned = Origin::Continue {
        session_id: "s".into(),
        at: None,
        after,
        total_anew: true,
    };
    turn.retry = Some(Retry::Text(Told::just(PromptText::own(
        "all that was said, and: go on",
    ))));
    turn.run(planned, prompt()).await;
    let argv = std::fs::read_to_string(started).unwrap();
    assert!(!argv.contains("--resume"), "{argv}");
}

#[tokio::test]
async fn a_message_that_an_undo_made_a_branch_gets_a_copy() {
    for restored in [false, true] {
        let (dir, app, mut turn) = new_turn();
        let started;
        (turn.setup.cli.bin, started) = cli_that_notes_its_start(dir.path());
        let after = answered_in_s(&app, turn.project_id, None);
        let mut reply = (app
            .store
            .get_node(answered_in_s(&app, turn.project_id, Some(after))))
        .unwrap()
        .unwrap();
        reply.claude_session_id = Some("other".into());
        app.store.save_node(&reply).unwrap();
        let continuation = reply.parent_id.unwrap();
        app.store.soft_delete_node(continuation).unwrap();
        answers_after(&app, &mut turn, after);
        let (mut session, old) = script::session(1);
        let (end, ends) = tokio::sync::oneshot::channel();
        session.ends_after = Some(ends);
        park_writer(&app, &turn, after, session);
        let (planned, said) = (planned_after(after), prompt());
        let undo = async {
            assert!(within(Duration::from_secs(5), || old.says.is_closed()).await);
            if restored {
                assert!(app.store.restore_node(continuation).unwrap());
            }
            end.send(()).unwrap();
        };
        tokio::join!(turn.run_once(None, &planned, &said), undo);
        let argv = std::fs::read_to_string(started).unwrap();
        assert_eq!(argv.contains("--fork-session"), restored, "{argv}");
    }
}

#[tokio::test]
async fn a_process_whose_session_only_its_result_named_is_known_to_write_there() {
    let (_dir, app, mut turn) = new_turn();
    let (session, old) = script::session(1);
    let DriverEvent::TurnEnd(mut end) = completed(false) else {
        unreachable!()
    };
    end.session_id = Some("s".into());
    old.says.send(DriverEvent::TurnEnd(end)).unwrap();
    let idle = Some(parked(&turn, session));
    turn.run_once(idle, &Origin::New, &prompt()).await;
    assert_eq!(app.live.list().len(), 1);
    assert!(app.live.alone("s", |tip| tip == turn.node.id).await);
    assert!(!old.open(), "it is parked and was left to write");
}

#[tokio::test]
async fn a_message_gets_a_copy_when_a_branch_went_on_in_its_session_after_it_was_planned() {
    for branch_was_faster in [false, true] {
        let (dir, app, mut turn) = new_turn();
        let started;
        (turn.setup.cli.bin, started) = cli_that_notes_its_start(dir.path());
        let after = answered_in_s(&app, turn.project_id, None);
        answers_after(&app, &mut turn, after);
        if branch_was_faster {
            answered_in_s(&app, turn.project_id, Some(after));
        }
        let planned = planned_after(after);
        turn.run_once(None, &planned, &prompt()).await;
        let argv = std::fs::read_to_string(started).unwrap();
        assert!(argv.contains("--resume s"), "{argv}");
        let cut = argv.contains("--resume-session-at u --fork-session");
        assert_eq!(cut, branch_was_faster, "{argv}");
    }
}

#[tokio::test]
async fn a_new_process_waits_until_the_old_one_of_its_session_has_ended() {
    let (dir, app, mut turn) = new_turn();
    let (bin, started) = (dir.path().join("claude.sh"), dir.path().join("started"));
    let named = bin.to_str().unwrap().into();
    (app.store.set_setting("global", "claude_bin", &named)).unwrap();
    let project = app.store.get_project(turn.project_id).unwrap().unwrap();
    let home = (app.store).update_project(project.id, None, None, None, Some(&project.path));
    home.unwrap().unwrap();

    let (mut session, old) = script::session(1);
    let (end, ends) = tokio::sync::oneshot::channel();
    session.ends_after = Some(ends);
    for said in [
        DriverEvent::Opened {
            session_id: "s".into(),
        },
        DriverEvent::ResumeAt("u".into()),
        completed(false),
    ] {
        old.says.send(said).unwrap();
    }
    let idle = Some(parked(&turn, session));
    turn.run_once(idle, &Origin::New, &prompt()).await;
    assert_eq!(app.live.list().len(), 1);

    let other_model = clerse_protocol::TurnOptions {
        model: Some("opus".into()),
        ..Default::default()
    };
    let (reply, text) = (turn.node.id, "go on".to_owned());
    let next =
        crate::execution::start::start_turn(&app, reply, text, other_model, vec![], 1, false);
    let next = next.unwrap().assistant_node.id;
    let limit = Duration::from_secs(5);
    assert!(
        within(limit, || old.says.is_closed()).await,
        "it is told to end"
    );
    let waits = waits_to_start(&app, next).await;
    assert!(waits && old.open(), "the old one has not ended yet");
    install_cli(&bin, &started);
    end.send(()).unwrap();
    assert!(within(limit, || started.exists()).await, "now it starts");
    assert!(!old.open());
}

#[tokio::test]
async fn the_session_of_a_branch_deleted_before_it_was_idle_ends() {
    let (_dir, app, mut turn) = new_turn();
    let (session, script) = script::session(1);
    script.says.send(completed(false)).unwrap();
    app.store.soft_delete_node(turn.node.id).unwrap();
    let idle = Some(parked(&turn, session));
    turn.run_once(idle, &Origin::New, &prompt()).await;
    assert_eq!(turn.node.status, NodeStatus::Done);
    assert!(app.live.list().is_empty());
}

#[tokio::test]
async fn a_session_ends_when_it_cannot_be_read_whether_its_branch_was_deleted() {
    let (dir, app, mut turn) = new_turn();
    let (session, script) = script::session(1);
    script.says.send(completed(false)).unwrap();
    let db = rusqlite::Connection::open(dir.path().join("clerse.db")).unwrap();
    db.execute_batch("ALTER TABLE nodes RENAME COLUMN deleted_at TO unread")
        .unwrap();
    assert!(app.store.is_hidden(turn.node.id).is_err());
    let window = app.store.window_head(turn.node.id).unwrap().unwrap();
    assert!(app.store.window_epoch(window).is_ok());
    let idle = Some(parked(&turn, session));
    turn.run_once(idle, &Origin::New, &prompt()).await;
    assert_eq!(turn.node.status, NodeStatus::Done);
    assert!(app.live.list().is_empty());
}

#[tokio::test]
async fn a_turn_of_the_clis_own_is_not_stored_in_a_branch_that_was_deleted_meanwhile() {
    let (_dir, app, turn) = new_turn();
    let (session, script) = script::session(1);
    let live = parked(&turn, session);
    let insert = |parent, role| {
        let (done, empty) = (NodeStatus::Done, NodeContent::default());
        let node = (app.store).insert_node(turn.project_id, Some(parent), role, done, empty);
        node.unwrap().id
    };
    let message = insert(turn.node.id, Role::User);
    let whose = Parked {
        tip: insert(message, Role::Assistant),
        project_id: turn.project_id,
        chat_root: turn.chat_root,
        setup: turn.setup.clone(),
    };
    let place = own_place(&app, &whose, true).ok().expect("a branch");
    let deleted = crate::features::chat::delete_branch(&app, message).await;
    deleted.expect("it sees no turn there");
    let lost = start_own_turn(&app, whose, place, &Woke::Unknown, live);
    let back = lost.expect_err("its place is gone");
    assert!(script.open());
    drop(back);
    assert!(!script.open());
    assert_eq!(app.store.subtree(message).unwrap().len(), 2);
}

#[tokio::test]
async fn a_request_that_goes_with_the_turn_is_refused() {
    let (_dir, app, mut turn) = new_turn();
    let DriverEvent::Ask(ask) = bash_ask() else {
        unreachable!()
    };
    let agent = Some("x".into());
    let (session, mut script) = asking_with(DriverEvent::Ask(Ask { agent, ..ask }));
    script.says.send(completed(false)).unwrap();
    let idle = Some(parked(&turn, session));
    turn.run_once(idle, &Origin::New, &prompt()).await;
    assert!(app.perms.pending().is_empty());
    assert_eq!(app.live.list().len(), 1);
    assert_eq!(script.stdin.try_recv().as_deref(), Ok("hi"));
    let no = script.stdin.try_recv().expect("it hears a no");
    assert!(no.starts_with("refused"), "{no}");
}

#[tokio::test]
async fn a_yes_that_was_not_said_is_corrected_though_the_session_is_killed() {
    let (_dir, app, mut turn) = new_turn();
    let bash = bash_ask();
    let DriverEvent::Ask(Ask { id: ask, .. }) = bash else {
        unreachable!()
    };
    let (session, mut script) = asking_with(bash);
    let cancel = turn.cancel.clone();
    let user = async {
        let id = open_request(&app).await;
        permissions::respond(&app, &id, Decision::Allow, None, None).unwrap();
        assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
        assert!(script.stdin.recv().await.unwrap().starts_with("Allow"));
        script.says.send(bash_ask()).unwrap();
        open_request(&app).await;
        let (told_no, why) = (false, "why".into());
        let late = DriverEvent::YesNotSaid { ask, told_no, why };
        script.says.send(late).unwrap();
        cancel.notify_one();
    };
    let (idle, prompt) = (parked(&turn, session), prompt());
    tokio::join!(turn.run_once(Some(idle), &Origin::New, &prompt), user);
    assert_eq!(turn.node.content.end, Some(EndReason::Cancelled));
    let decided = permissions::decided_in_log(&app);
    assert!(decided.is_empty(), "no yes was heard: {decided:?}");
}

#[tokio::test]
async fn a_session_that_ends_in_a_turn_fails_it_in_the_drivers_words() {
    let (_dir, app, mut turn) = new_turn();
    let (session, script) = script::session(1);
    script.says.send(DriverEvent::Text("half".into())).unwrap();
    drop(script.says);
    let idle = Some(parked(&turn, session));
    turn.run_once(idle, &Origin::New, &prompt()).await;
    let node = app.store.get_node(turn.node.id).unwrap().unwrap();
    assert_eq!(node.status, NodeStatus::Error);
    assert_eq!(node.content.end, Some(EndReason::Crashed));
    assert_eq!(node.content.error.as_deref(), Some("the script is over"));
    assert_eq!(node.content.text, "half", "what it said is kept");
}

#[tokio::test]
async fn a_new_session_hears_the_history_when_the_one_of_a_stopped_reply_is_gone() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, app, mut turn) = new_turn();
    let (bin, heard) = (dir.path().join("claude.sh"), dir.path().join("heard"));
    let result =
        r#"{"type":"result","subtype":"success","is_error":false,"result":"x","session_id":"s"}"#;
    let cli = format!(
        "#!/bin/sh\nread -r line\nprintf '%s' \"$line\" > '{}'\necho '{result}'\n",
        heard.display()
    );
    std::fs::write(&bin, cli).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    turn.setup.cli.bin = bin;
    turn.setup.folders = Folders::just(Folder::of(&app, dir.path()));
    let folder = dir.path().to_str().unwrap();
    app.store.add_project(folder, "of this test").unwrap();

    let (session, script) = script::session(1);
    drop(script.stdin);
    let whose = Parked {
        tip: 7,
        project_id: turn.project_id,
        chat_root: turn.chat_root,
        setup: turn.setup.clone(),
    };
    pool::park(&app, whose, parked(&turn, session));
    turn.reuse = Some(Reuse {
        tip: 7,
        stopped: Some(PromptText::own("go on")),
    });
    let id = turn.node.id;
    let replayed = Some(clerse_protocol::Replayed {
        left_out: 2,
        views_left_out: vec![],
    });
    turn.node.content.replayed = replayed.clone();
    let prompt = Prompt {
        text: PromptText::own("all that was said, and: go on"),
        attachments: vec![],
    };
    turn.run(Origin::New, prompt).await;
    let heard = std::fs::read_to_string(heard).unwrap();
    assert!(heard.contains("all that was said, and: go on"), "{heard}");
    let node = app.store.get_node(id).unwrap().unwrap();
    assert_eq!(node.status, NodeStatus::Done, "{:?}", node.content.error);
    assert!(node.content.resume_fallback, "and the reply says so");
    assert_eq!(node.content.replayed, replayed);
}

#[tokio::test]
async fn a_reply_that_cannot_be_saved_ends_with_the_reason() {
    for at_the_end in [false, true] {
        let (dir, app, mut turn) = new_turn();
        let mut events = app.events.subscribe();
        let (session, script) = script::session(1);
        let long = "x".repeat(20_000);
        script.says.send(DriverEvent::Text(long.clone())).unwrap();
        let next = if at_the_end {
            completed(true)
        } else {
            DriverEvent::BlockEnd
        };
        script.says.send(next).unwrap();
        app.store.fill_disk(true);
        let (idle, prompt) = (Some(parked(&turn, session)), prompt());
        turn.run_once(idle, &Origin::New, &prompt).await;

        assert!(!script.open(), "its process does not go on");
        let id = turn.node.id;
        let node = app.store.get_node(id).unwrap().unwrap();
        assert_eq!(node.status, NodeStatus::Error);
        assert_eq!(node.content.end, Some(EndReason::NotSaved));
        assert_eq!(node.content.text, long);
        let why = node.content.error.unwrap();
        assert!(why.contains("is full"), "{why}");
        assert!(why.contains(&*dir.path().to_string_lossy()), "{why}");
        assert_eq!(app.store.running_since(turn.project_id).unwrap(), None);
        let told = std::iter::from_fn(|| events.try_recv().ok())
            .any(|(_, e)| matches!(&e.event, Event::Error { message, .. } if *message == why));
        assert!(told);

        app.store.fill_disk(false);
        let other = app.store.get_node(turn.chat_root).unwrap().unwrap();
        app.store.save_node(&other).unwrap();
        assert_eq!(app.store.unsaved(id), None);
        let node = app.store.get_node(id).unwrap().unwrap();
        assert_eq!(node.status, NodeStatus::Error);
        assert_eq!(node.content.text, long);
    }
}

#[tokio::test]
async fn a_reply_that_was_saved_late_still_ends() {
    let (_dir, app, mut turn) = new_turn();
    let (mut session, script) = script::session(1);
    let (dead, dies) = tokio::sync::oneshot::channel();
    session.dies = Some(dies);
    let long = "x".repeat(20_000);
    script.says.send(DriverEvent::Text(long.clone())).unwrap();
    script.says.send(DriverEvent::BlockEnd).unwrap();
    app.store.fill_disk(true);
    let (idle, prompt) = (Some(parked(&turn, session)), prompt());
    let (id, root) = (turn.node.id, turn.chat_root);
    let room_again = async {
        script.says.closed().await;
        app.store.fill_disk(false);
        let other = app.store.get_node(root).unwrap().unwrap();
        app.store.save_node(&other).unwrap();
        assert_eq!(app.store.unsaved(id), None);
        drop(dead);
    };
    tokio::join!(turn.run_once(idle, &Origin::New, &prompt), room_again);
    let node = app.store.get_node(id).unwrap().unwrap();
    assert_eq!(node.status, NodeStatus::Error);
    assert_eq!(node.content.end, Some(EndReason::NotSaved));
    assert!(node.content.error.unwrap().contains("is full"));
    assert_eq!(node.content.text, long);
}

async fn stopped(
    turn: &mut Turn,
    session: script::ScriptSession,
    mut script: script::Script,
    cli: impl AsyncFnOnce(&mut script::Script),
) -> script::Script {
    script.says.send(opened()).unwrap();
    script.says.send(DriverEvent::Text("half".into())).unwrap();
    let cancel = turn.cancel.clone();
    let user = async {
        assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
        tokio::time::sleep(Duration::from_millis(5)).await;
        cancel.notify_one();
        assert_eq!(script.stdin.recv().await.as_deref(), Some("interrupt"));
        cli(&mut script).await;
    };
    let (idle, prompt) = (Some(parked(turn, session)), prompt());
    tokio::join!(turn.run_once(idle, &Origin::New, &prompt), user);
    script
}

#[tokio::test]
async fn a_call_that_a_stop_cuts_off_is_stored_as_stopped() {
    let (_dir, app, mut turn) = new_turn();
    let mut events = app.events.subscribe();
    let (session, script) = script::session(1);
    stopped(&mut turn, session, script, async |cli| {
        let start = ToolStart {
            id: "t".into(),
            name: "Bash".into(),
            kind: ToolKind::Command,
            input: serde_json::json!({"command": "sleep 60"}),
        };
        let end = ToolEnd {
            id: "t".into(),
            output: String::new(),
            whole: None,
            is_error: true,
            stopped: Some(ToolStop::DuringRun),
            files: vec![],
        };
        cli.says.send(DriverEvent::ToolStart(start)).unwrap();
        cli.says.send(DriverEvent::ToolEnd(end)).unwrap();
        cli.says.send(ended(End::Interrupted)).unwrap();
    })
    .await;
    let stored = app.store.get_node(turn.node.id).unwrap().unwrap();
    assert_eq!(stored.content.tools[0].stopped, Some(ToolStop::DuringRun));
    let told = std::iter::from_fn(|| events.try_recv().ok()).any(|(_, e)| {
        let during = Some(ToolStop::DuringRun);
        matches!(&e.event, Event::ToolResult { stopped, .. } if *stopped == during)
    });
    assert!(told);
}

#[tokio::test]
async fn the_model_of_a_reply_is_told_while_it_runs() {
    let (_dir, app, mut turn) = new_turn();
    let mut events = app.events.subscribe();
    let (session, script) = script::session(1);
    let (running, id) = (app.clone(), turn.node.id);
    stopped(&mut turn, session, script, async |cli| {
        for _ in 0..2 {
            cli.says.send(DriverEvent::Model("m".into())).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        let stored = running.store.get_node(id).unwrap().unwrap();
        assert_eq!(stored.status, NodeStatus::Streaming);
        assert_eq!(stored.content.model.as_deref(), Some("m"));
        cli.says.send(ended(End::Interrupted)).unwrap();
    })
    .await;
    let told = std::iter::from_fn(|| events.try_recv().ok()).filter(|(_, e)| {
        matches!(&e.event, Event::NodeUpdated { node } if node.status == NodeStatus::Streaming
            && node.content.model.as_deref() == Some("m") && node.content.text == "half")
    });
    assert_eq!(told.count(), 1);
}

fn ended(end: End) -> DriverEvent {
    let DriverEvent::TurnEnd(t) = completed(false) else {
        unreachable!()
    };
    DriverEvent::TurnEnd(TurnEnd {
        end,
        cost_turn: Some(0.25),
        ..t
    })
}

#[tokio::test]
async fn a_stop_lets_the_cli_end_the_turn_and_keeps_what_it_said_and_cost() {
    let (_dir, app, mut turn) = new_turn();
    let mut events = app.events.subscribe();
    let (session, script) = script::session(1);
    stopped(&mut turn, session, script, async |cli| {
        cli.says
            .send(DriverEvent::Text(" and more".into()))
            .unwrap();
        cli.says.send(ended(End::Interrupted)).unwrap();
    })
    .await;
    let c = &turn.node.content;
    assert_eq!(c.end, Some(EndReason::Cancelled));
    assert_eq!(c.error.as_deref(), Some("cancelled"));
    assert_eq!((c.text.as_str(), c.cost_usd), ("half and more", Some(0.25)));
    assert_eq!(turn.node.status, NodeStatus::Error);
    let mut said = vec![];
    while let Ok((_, ev)) = events.try_recv() {
        match &ev.event {
            Event::Error { reason, .. } => said.push(*reason),
            Event::Result { .. } => panic!("a stopped turn has no result"),
            _ => {}
        }
    }
    assert_eq!(said, [Some(EndReason::Cancelled)]);
}

#[tokio::test]
async fn the_cost_of_a_report_stays_on_a_reply_that_has_none_of_its_own() {
    let unsent = || {
        let DriverEvent::TurnEnd(t) = completed(false) else {
            unreachable!()
        };
        DriverEvent::TurnEnd(TurnEnd {
            end: End::Interrupted,
            unsent: true,
            ..t
        })
    };
    for (end, cost) in [
        (Some(unsent()), 0.5),
        (Some(ended(End::Interrupted)), 0.75),
        (None, 0.5),
    ] {
        let (_dir, app, mut turn) = new_turn();
        let (session, script) = script::session(1);
        stopped(&mut turn, session, script, async |cli| {
            let own = DriverEvent::OwnTurn { cost: Some(0.5) };
            cli.says.send(own).unwrap();
            if let Some(end) = end {
                cli.says.send(end).unwrap();
            }
        })
        .await;
        let stored = app.store.get_node(turn.node.id).unwrap().unwrap();
        assert_eq!(stored.content.end, Some(EndReason::Cancelled));
        assert_eq!(stored.content.cost_usd, Some(cost));
    }
}

#[tokio::test]
async fn a_cli_that_does_not_react_to_a_stop_is_killed() {
    let (_dir, _app, mut turn) = new_turn();
    let (session, script) = script::session(1);
    let script = stopped(&mut turn, session, script, async |_| {}).await;
    assert_eq!(turn.node.content.end, Some(EndReason::Cancelled));
    assert_eq!(turn.node.content.text, "half");
    assert!(!script.open());
}

#[tokio::test]
async fn however_a_turn_ends_after_a_stop_it_was_stopped_unless_the_reply_was_complete() {
    let failed = End::Failed {
        reason: EndReason::Overloaded,
        api_status: Some(529),
        message: "overloaded".into(),
        log: None,
    };
    for (end, reason) in [
        (failed, EndReason::Cancelled),
        (End::SessionGone, EndReason::Cancelled),
        (End::Completed, EndReason::Completed),
    ] {
        let (_dir, _app, mut turn) = new_turn();
        turn.retry = Some(Retry::Text(Told {
            text: PromptText::own("again"),
            replayed: None,
        }));
        let (session, script) = script::session(1);
        stopped(&mut turn, session, script, async |cli| {
            cli.says.send(ended(end)).unwrap();
        })
        .await;
        assert_eq!(turn.node.content.end, Some(reason));
        assert!(!turn.resume_miss, "a stopped message is not sent again");
    }
}

#[tokio::test]
async fn a_turn_that_is_being_stopped_asks_nobody() {
    let (_dir, app, mut turn) = new_turn();
    let (session, script) = script::session(1);
    let mut script = stopped(&mut turn, session, script, async |cli| {
        cli.says.send(bash_ask()).unwrap();
        cli.says.send(ended(End::Interrupted)).unwrap();
    })
    .await;
    assert_eq!(turn.node.content.end, Some(EndReason::Cancelled));
    assert!(app.perms.pending().is_empty());
    assert!(script.open(), "what it runs in the background goes on");
    assert!(script.stdin.try_recv().is_err(), "no answer was written");
}

#[tokio::test]
async fn a_stop_with_an_open_ask_ends_the_session_and_answers_nothing() {
    let (_dir, app, mut turn) = new_turn();
    let (session, mut script) = script::session(1);
    script.says.send(bash_ask()).unwrap();
    let cancel = turn.cancel.clone();
    let stop = async {
        while app.perms.pending().is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        cancel.notify_one();
    };
    let idle = Some(parked(&turn, session));
    let prompt = prompt();
    tokio::join!(turn.run_once(idle, &Origin::New, &prompt), stop);
    assert_eq!(turn.node.content.end, Some(EndReason::Cancelled));
    assert!(app.perms.pending().is_empty());
    assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
    assert_eq!(script.stdin.recv().await, None, "no answer was written");
}

#[tokio::test]
async fn a_finished_session_is_parked_unless_it_starts_a_turn_of_its_own() {
    for woken in [false, true] {
        let (_dir, app, mut turn) = new_turn();
        let (session, script) = script::session(1);
        script.says.send(completed(true)).unwrap();
        let last = if woken {
            DriverEvent::SelfTurn
        } else {
            DriverEvent::Context(None)
        };
        script.says.send(last).unwrap();
        let idle = Some(parked(&turn, session));
        turn.run_once(idle, &Origin::New, &prompt()).await;
        assert_eq!(turn.node.status, NodeStatus::Done, "{woken}");
        assert_eq!(app.live.list().is_empty(), woken);
        assert_eq!(script.open(), !woken);
    }
}

#[tokio::test]
async fn a_stop_that_lands_after_the_result_does_not_turn_a_done_turn_into_cancelled() {
    for context_follows in [false, true] {
        let (_dir, app, mut turn) = new_turn();
        let (session, script) = script::session(1);
        script.says.send(started("b1")).unwrap();
        let cancel = turn.cancel.clone();
        let script = stopped(&mut turn, session, script, async |cli| {
            cancel.notify_one();
            cli.says.send(completed(context_follows)).unwrap();
            cli.says.send(DriverEvent::Context(None)).unwrap();
        })
        .await;
        assert_eq!(turn.node.status, NodeStatus::Done);
        assert_eq!(turn.node.content.end, Some(EndReason::Completed));
        assert_eq!(app.live.list().len(), 1, "it can take the next message");
        assert!(script.open(), "and what it runs goes on");
        assert_eq!(app.shells.count(), 1);
    }
}

#[tokio::test]
async fn a_stop_that_lands_after_the_result_still_ends_the_agents() {
    let (_dir, _app, mut turn) = new_turn();
    let (mut session, mut script) = script::session(1);
    session.agents_open = true;
    let (idle, cancel, prompt) = (parked(&turn, session), turn.cancel.clone(), prompt());
    let user = async {
        assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
        script.says.send(completed(true)).unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
        cancel.notify_one();
        script.says.send(DriverEvent::Context(None)).unwrap();
    };
    tokio::join!(turn.run_once(Some(idle), &Origin::New, &prompt), user);
    assert_eq!(turn.node.status, NodeStatus::Done);
    let heard = tokio::time::timeout(Duration::from_secs(5), script.stdin.recv()).await;
    assert_eq!(heard.unwrap().as_deref(), Some("interrupt"));
}

#[tokio::test(start_paused = true)]
async fn a_stop_that_takes_the_message_back_still_ends_the_agents_that_work() {
    let (_dir, _app, mut turn) = new_turn();
    let (mut session, mut script) = script::session(1);
    session.agents_open = true;
    let (idle, cancel, prompt) = (parked(&turn, session), turn.cancel.clone(), prompt());
    let user = async {
        assert_eq!(script.stdin.recv().await.as_deref(), Some("hi"));
        cancel.notify_one();
        assert_eq!(script.stdin.recv().await.as_deref(), Some("interrupt"));
        let DriverEvent::TurnEnd(end) = completed(false) else {
            unreachable!()
        };
        let taken_back = TurnEnd {
            end: End::Interrupted,
            unsent: true,
            ..end
        };
        script.says.send(DriverEvent::TurnEnd(taken_back)).unwrap();
    };
    tokio::join!(turn.run_once(Some(idle), &Origin::New, &prompt), user);
    assert_eq!(turn.node.content.end, Some(EndReason::Cancelled));
    let heard = tokio::time::timeout(Duration::from_secs(5), script.stdin.recv()).await;
    assert_eq!(heard.unwrap().as_deref(), Some("interrupt"));
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!script.open(), "agents that do not stop end with it");
}

#[tokio::test]
async fn what_comes_late_for_a_deleted_reply_is_saved_and_brings_it_back_in_no_client() {
    let (_dir, app, mut turn) = new_turn();
    turn.handle(bash_call());
    turn.handle(bash_ask());
    turn.node.content.cost_usd = Some(1.0);
    turn.save();
    let (id, message) = (turn.node.id, turn.chat_root);
    assert!(app.store.soft_delete_node(message).unwrap());
    let mut events = app.events.subscribe();
    let mut updated = || {
        std::iter::from_fn(|| events.try_recv().ok())
            .any(|(_, e)| matches!(&e.event, Event::NodeUpdated { node } if node.id == id))
    };
    let no = PermUpdate {
        tool_use_id: "t1".into(),
        outcome: PermissionOutcome::Denied,
        resolved_at: now_ms(),
        message: None,
        answers: None,
    };
    add_own_turn(&app, id, Some(0.5));
    reply::answer_late(&app, id, &no);
    assert!(!updated());
    let c = app.store.get_node(id).unwrap().unwrap().content;
    let outcome = c.tools[0].permission.as_ref().unwrap().outcome;
    assert_eq!(
        (c.cost_usd, outcome),
        (Some(1.5), PermissionOutcome::Denied)
    );

    assert!(app.store.restore_node(message).unwrap());
    add_own_turn(&app, id, Some(0.5));
    assert!(updated());
}

#[tokio::test]
async fn a_stopped_session_is_kept_if_it_had_begun_or_something_runs_in_it() {
    for (begun, shell) in [(true, false), (false, true), (false, false)] {
        let (_dir, app, mut turn) = new_turn();
        let (session, mut script) = script::session(1);
        if begun {
            script.says.send(opened()).unwrap();
            script.says.send(DriverEvent::Text("half".into())).unwrap();
        }
        if shell {
            script.says.send(started("b1")).unwrap();
        }
        let idle = Some(parked(&turn, session));
        let (cancel, prompt) = (turn.cancel.clone(), prompt());
        let user = async {
            script.stdin.recv().await;
            tokio::time::sleep(Duration::from_millis(5)).await;
            cancel.notify_one();
            script.stdin.recv().await;
            script.says.send(ended(End::Interrupted)).unwrap();
        };
        tokio::join!(turn.run_once(idle, &Origin::New, &prompt), user);
        assert_eq!(turn.node.content.end, Some(EndReason::Cancelled));
        assert_eq!(app.live.list().len(), usize::from(begun || shell));
        assert_eq!(script.open(), begun || shell);
        assert_eq!(app.shells.count(), u32::from(shell));
    }
}

fn opened() -> DriverEvent {
    let session_id = "s".into();
    DriverEvent::Opened { session_id }
}

#[tokio::test]
async fn the_session_of_a_reply_is_stored_as_soon_as_its_cli_names_it() {
    let (_dir, app, mut turn) = new_turn();
    turn.node.content.model = Some("m".into());
    turn.handle(opened());
    turn.handle(DriverEvent::Model("m".into()));
    let stored = app.store.get_node(turn.node.id).unwrap().unwrap();
    assert_eq!(stored.status, NodeStatus::Streaming);
    assert_eq!(stored.claude_session_id.as_deref(), Some("s"));
}

fn started(task: &str) -> DriverEvent {
    DriverEvent::Background(BackgroundLine::Started {
        task: task.into(),
        shell: Some(("toolu_1".into(), "Wait".into())),
    })
}

#[tokio::test]
async fn what_a_failed_turn_left_running_is_ended_or_stays_a_shell() {
    let task = || "b1".to_owned();
    let ends = BackgroundLine::Ended {
        task: task(),
        status: ShellStatus::Stopped,
        exit_code: None,
        output: None,
    };
    let stays = BackgroundLine::NotEnded {
        task: task(),
        why: "it may still run".into(),
    };
    for (line, status) in [(ends, ShellStatus::Stopped), (stays, ShellStatus::Running)] {
        let runs = status == ShellStatus::Running;
        let (_dir, app, mut turn) = new_turn();
        let (session, script) = script::session(1);
        let idle = Some(parked(&turn, session.leaving(line, !runs)));
        script.says.send(started("b1")).unwrap();
        let failed = End::Failed {
            reason: EndReason::CliError,
            api_status: None,
            message: "no".into(),
            log: None,
        };
        script.says.send(ended(failed)).unwrap();
        turn.run_once(idle, &Origin::New, &prompt()).await;
        assert_eq!(turn.node.status, NodeStatus::Error);
        let shells = app.store.shells(turn.chat_root).unwrap();
        let is: Vec<_> = shells.iter().map(|s| s.status).collect();
        assert_eq!(is, [status]);
        assert_eq!(script.open(), runs);
        assert_eq!(app.live.list().len(), usize::from(runs));
        assert_eq!(app.shells.count(), u32::from(runs), "it can be stopped");
    }
}

#[tokio::test]
async fn a_failed_turn_of_an_archived_chat_keeps_no_process() {
    let (_dir, app, mut turn) = new_turn();
    let archive = ChatPatch {
        title: None,
        tab_named: None,
        description: None,
        by: Author::Owner,
        collection: None,
        state: Some(ItemState::Archived),
        off_canvas: None,
    };
    update_chat(&app, turn.chat_root, archive).unwrap();
    let (session, script) = script::session(1);
    let unknown = BackgroundLine::Told { task: "b1".into() };
    let idle = Some(parked(&turn, session.leaving(unknown, false)));
    let failed = End::Failed {
        reason: EndReason::CliError,
        api_status: None,
        message: "no".into(),
        log: None,
    };
    script.says.send(ended(failed)).unwrap();
    turn.run_once(idle, &Origin::New, &prompt()).await;
    assert_eq!(turn.node.status, NodeStatus::Error);
    assert_eq!(app.live.list().len(), 0);
    tokio::time::timeout(Duration::from_secs(10), async {
        while script.open() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("its session is dropped");
}

#[tokio::test]
async fn the_shell_of_a_subagent_shows_its_command() {
    let (_dir, app, mut turn) = new_turn();
    turn.handle(DriverEvent::ToolStart(ToolStart {
        id: "toolu_agent".into(),
        name: "Agent".into(),
        kind: ToolKind::Agent,
        input: serde_json::json!({"description": "d", "prompt": "p"}),
    }));
    turn.handle(DriverEvent::Agent(AgentLine::ToolUse(Box::new(
        SubagentToolUseLine {
            parent_tool_use_id: "toolu_agent".into(),
            tool_use_id: "toolu_1".into(),
            name: "Bash".into(),
            kind: ToolKind::Command,
            input: serde_json::json!({"command": "rm -r build", "description": "Wait"}),
            model: None,
            agent_id: None,
            subagent_type: None,
            task_description: None,
        },
    ))));
    turn.handle(started("b1"));
    let shells = app.store.shells(turn.chat_root).unwrap();
    let is: Vec<_> = (shells.iter())
        .map(|s| (&s.command[..], &s.title[..]))
        .collect();
    assert_eq!(is, [("rm -r build", "Wait")]);
}

#[tokio::test]
async fn a_shell_that_ends_in_its_own_turn_was_waited_for_and_can_be_told_there() {
    let (_dir, app, mut turn) = new_turn();
    let (session, script) = script::session(1);
    script.says.send(started("b1")).unwrap();
    for said in [
        BackgroundLine::Ended {
            task: "b1".into(),
            status: ShellStatus::Failed,
            exit_code: Some(3),
            output: None,
        },
        BackgroundLine::Told { task: "b1".into() },
    ] {
        script.says.send(DriverEvent::Background(said)).unwrap();
    }
    script
        .says
        .send(DriverEvent::OwnTurn { cost: Some(0.5) })
        .unwrap();
    script.says.send(completed(false)).unwrap();
    let idle = Some(parked(&turn, session));
    turn.run_once(idle, &Origin::New, &prompt()).await;
    let shells = app.store.shells(turn.chat_root).unwrap();
    assert_eq!(shells.len(), 1);
    let s = &shells[0];
    assert_eq!((s.status, s.exit_code), (ShellStatus::Failed, Some(3)));
    assert!(s.waited && s.told);
    assert_eq!(s.parent_node_id, turn.node.id);
    assert_eq!(app.shells.count(), 0);
}

#[tokio::test]
async fn the_views_of_an_agents_calls_are_told_anew_when_its_reply_ends() {
    use clerse_protocol::{ViewItem, ViewState};
    use serde_json::json;
    for agent in [None, Some(7)] {
        let (_dir, app, mut turn) = new_turn();
        turn.node.content.agent_id = agent;
        let item: ViewItem = serde_json::from_value(json!({
            "kind": "output", "title": "ls", "node_id": turn.node.id, "tool_use_id": "t1",
        }))
        .unwrap();
        let project = turn.project_id;
        (app.store
            .insert_view(project, None, None, ViewState::Open, item))
        .unwrap();
        let mut events = app.events.subscribe();
        turn.handle(ended(End::Completed));
        let mut told = 0;
        while let Ok((_, e)) = events.try_recv() {
            told += usize::from(matches!(&e.event, Event::ViewUpdated { .. }));
        }
        assert_eq!(told, usize::from(agent.is_some()));
    }
}

#[tokio::test]
async fn a_send_and_the_end_of_its_reply_each_ask_once_for_the_disk() {
    let (_dir, app, mut turn) = new_turn();
    let asked = || {
        let once = stop_pending(app.store.to_disk());
        assert!(!stop_pending(app.store.to_disk()));
        once
    };
    let (project, parent) = (turn.project_id, Some(turn.node.id));
    let text = NodeContent::default;
    (app.store)
        .insert_turn(1, project, parent, text(), text(), Default::default())
        .unwrap();
    assert!(asked(), "a new message");
    let draft = (app.store.insert_draft(
        None,
        project,
        parent,
        text(),
        Starts::Branch(Default::default()),
    ))
    .unwrap();
    assert!(!asked(), "nothing was sent");
    let sent = app.store.send_draft(
        draft.id,
        |n| n.status = NodeStatus::Done,
        text(),
        Default::default(),
    );
    assert!(sent.unwrap().is_some());
    assert!(asked(), "a draft");
    turn.handle(DriverEvent::Text("yes".into()));
    turn.handle(DriverEvent::BlockEnd);
    assert!(!asked(), "the reply runs");
    turn.handle(ended(End::Completed));
    assert!(asked(), "its end");
    let (_dir, app, mut turn) = new_turn();
    turn.fail(EndReason::Crashed, "gone".into());
    assert!(stop_pending(app.store.to_disk()), "a reply that failed");
}

#[tokio::test]
async fn a_call_that_is_still_written_is_shown_and_never_kept() {
    let (dir, app, mut turn) = new_turn();
    let tool = |input| ToolStart {
        id: "w".into(),
        name: "Write".into(),
        kind: ToolKind::Edit,
        input,
    };
    let path = serde_json::json!({"file_path": "/p/a.md"});
    let id = turn.node.id;
    let read = || app.store.get_node(id).unwrap().unwrap().content;
    turn.handle(DriverEvent::ToolComing(Some(tool(Default::default()))));
    let since = read().coming.unwrap().started_at;
    turn.handle(DriverEvent::ToolComing(Some(tool(path.clone()))));
    turn.save();
    let coming = read().coming.unwrap();
    assert_eq!((&coming.input, coming.started_at), (&path, since));
    assert!(read().tools.is_empty());
    let raw = rusqlite::Connection::open(dir.path().join("clerse.db")).unwrap();
    let row = "SELECT content_json FROM nodes WHERE id = ?1";
    let row: String = raw.query_row(row, [id], |r| r.get(0)).unwrap();
    assert!(!row.contains("coming"), "a crash leaves none: {row}");

    turn.handle(DriverEvent::ToolStart(tool(path)));
    let now = read();
    assert_eq!((now.coming, now.tools.len()), (None, 1));

    turn.handle(DriverEvent::ToolComing(Some(tool(Default::default()))));
    turn.handle(DriverEvent::ToolComing(None));
    assert_eq!(read().coming, None);
    turn.handle(DriverEvent::ToolComing(Some(tool(Default::default()))));
    turn.fail(EndReason::Cancelled, "cancelled".into());
    let over = read();
    assert_eq!((over.coming, turn.node.content.coming.take()), (None, None));
    assert_eq!(over.tools.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_agent_ends_when_the_one_it_waits_for_gives_no_sign_for_an_hour() {
    for its_report_has_begun in [false, true] {
        an_agent_hears_nothing_for_an_hour(its_report_has_begun).await;
    }
}

fn run_by_an_agent(app: &App, turn: &mut Turn) {
    let agent = clerse_protocol::Agent {
        description: "count".into(),
        account_id: Some(1),
        ..clerse_protocol::Agent::started(turn.project_id, turn.node.id, "a", 1)
    };
    let content = NodeContent::default;
    let (agent, _, reply) = (app.store)
        .insert_agent(&agent, content(), content())
        .unwrap();
    turn.node = reply;
    turn.spawned = Some(Spawned::new(agent, false));
}

#[tokio::test(start_paused = true)]
async fn a_helper_that_waits_for_the_users_yes_is_not_silent() {
    let (_dir, app, mut turn) = new_turn();
    tokio::spawn(quiet::run(app.clone()));
    let head = turn.chat_root;
    run_by_an_agent(&app, &mut turn);
    let reply = turn.node.id;
    turn.spawned.as_mut().unwrap().begins(&app, reply);
    let (session, script) = script::session(1);
    let waits = || app.store.waiting_notes(head).unwrap().len();
    let minutes = |minutes: u64| move_clock(Duration::from_secs(minutes * 60));
    let since = || crate::features::agents::list(&app, head).unwrap()[0].quiet_since;
    let cli = async {
        minutes(4).await;
        script.says.send(bash_call()).unwrap();
        minutes(4).await;
        assert_eq!(waits(), 0, "what its CLI says is a sign");
        script.says.send(bash_ask()).unwrap();
        minutes(24).await;
        assert_eq!((waits(), since()), (0, None), "the card is open");
        let ask = open_request(&app).await;
        permissions::respond(&app, &ask, Decision::Allow, None, None).unwrap();
        minutes(4).await;
        assert_eq!(waits(), 0, "the time begins with the answer");
        minutes(2).await;
        assert_eq!(waits(), 1);
        minutes(15).await;
        assert!(since().is_some());
        script.says.send(completed(false)).unwrap();
    };
    let (idle, prompt) = (parked(&turn, session), prompt());
    tokio::join!(turn.run_once(Some(idle), &Origin::New, &prompt), cli);
    assert_eq!((turn.node.status, since()), (NodeStatus::Done, None));
}

#[tokio::test(start_paused = true)]
async fn a_helper_whose_cli_never_says_a_word_is_silent_from_its_start() {
    let (dir, app, mut turn) = new_turn();
    let head = turn.chat_root;
    run_by_an_agent(&app, &mut turn);
    let bin = dir.path().join("claude.sh");
    install_cli(&bin, &dir.path().join("started"));
    let mut script = std::fs::read_to_string(&bin).unwrap();
    script.push_str("exec sleep 600\n");
    std::fs::write(&bin, script).unwrap();
    turn.setup.cli.bin = bin;
    tokio::spawn(quiet::run(app.clone()));
    let prompt = prompt();
    let noted = async {
        while app.store.waiting_notes(head).unwrap().is_empty() {
            move_clock(Duration::from_secs(60)).await;
        }
    };
    tokio::select! {
        () = turn.run_turn(Origin::New, prompt) => panic!("{:?}", turn.node.content.error),
        () = noted => {}
    }
}

#[tokio::test]
async fn an_answer_that_lacks_the_report_of_one_agent_says_so_though_another_reported() {
    for (untold, end) in [
        (vec![], EndReason::Completed),
        (vec!["a".to_owned()], EndReason::CliError),
    ] {
        let (_dir, app, mut turn) = new_turn();
        run_by_an_agent(&app, &mut turn);
        let (mut session, script) = script::session(1);
        session.untold = untold;
        script.says.send(completed(false)).unwrap();
        let (idle, prompt) = (parked(&turn, session), prompt());
        turn.run_once(Some(idle), &Origin::New, &prompt).await;
        assert_eq!(turn.node.content.end, Some(end));
    }
}

async fn an_agent_hears_nothing_for_an_hour(its_report_has_begun: bool) {
    let (_dir, app, mut turn) = new_turn();
    run_by_an_agent(&app, &mut turn);
    let (mut session, script) = script::session(1);
    session.agents_open = true;
    let asks = Ask {
        agent: Some("a1".into()),
        ..match bash_ask() {
            DriverEvent::Ask(ask) => ask,
            _ => unreachable!(),
        }
    };
    let hour = pool::DEFAULT_IDLE_SECS;
    let cli = async {
        script.says.send(completed(false)).unwrap();
        if its_report_has_begun {
            script.says.send(DriverEvent::Woken(Woke::Unknown)).unwrap();
        }
        tokio::time::sleep(Duration::from_secs(hour - 1)).await;
        script.says.send(DriverEvent::Ask(asks)).unwrap();
        tokio::time::sleep(Duration::from_secs(hour * 3)).await;
        assert!(script.open());
        let ask = open_request(&app).await;
        permissions::respond(&app, &ask, Decision::Deny, None, None).unwrap();
        tokio::time::sleep(Duration::from_secs(hour - 1)).await;
        assert!(script.open());
        Instant::now()
    };
    let (idle, prompt) = (parked(&turn, session), prompt());
    let run = turn.run_once(Some(idle), &Origin::New, &prompt);
    let run = tokio::time::timeout(Duration::from_secs(hour * 9), run);
    let (ended, late) = tokio::join!(run, cli);
    ended.expect("it ends");
    assert!(late.elapsed() < Duration::from_secs(5));
    assert_eq!(turn.node.status, NodeStatus::Error);
    assert!(
        turn.node
            .content
            .error
            .unwrap()
            .contains("no sign for an hour")
    );
}

#[test]
fn an_image_does_not_go_again_to_a_cli_that_takes_none() {
    let (_dir, app, mut turn) = new_turn();
    turn.setup.cli.driver = clerse_protocol::Driver::Antigravity;
    let link = |kind: &str, title: &str, words: serde_json::Value| {
        let item = serde_json::json!({"kind": kind, "title": title, "text": words["text"],
            "media_type": words["media_type"], "data": words["data"]});
        let item = serde_json::from_value(item).unwrap();
        let (project, message) = (turn.project_id, turn.node.parent_id);
        let state = clerse_protocol::ViewState::Open;
        (app.store.insert_view(project, None, message, state, item)).unwrap()
    };
    let image = serde_json::json!({"media_type": "image/png", "data": "aGk="});
    let image = link("image", "shot", image);
    let note = link("note", "plan", serde_json::json!({"text": "try x"}));
    let mut prompt = Prompt {
        text: PromptText::own("go"),
        attachments: vec![],
    };
    let (along, left_out) = turn.link_again(&mut prompt).unwrap();
    assert_eq!(along, [note.id]);
    assert_eq!(prompt.attachments.len(), 1);
    assert_eq!(
        (left_out[0].view_id, left_out[0].name.as_str()),
        (image.id, "shot")
    );
}

#[tokio::test]
async fn a_call_of_a_helper_is_no_call_of_the_reply_to_the_user() {
    let (_dir, _app, mut turn) = new_turn();
    let calls = Arc::<Calls>::default();
    calls.begin(turn.node.id, &turn.setup);
    turn.calls = Some(calls.clone());
    let input = serde_json::json!({"text": "look at it"});
    let (name, kind) = (agent_tools::OPEN_ROW.to_owned(), ToolKind::Other);
    turn.handle(DriverEvent::Agent(AgentLine::ToolUse(Box::new(
        SubagentToolUseLine {
            parent_tool_use_id: "toolu_1".into(),
            tool_use_id: "its".into(),
            name: name.clone(),
            kind,
            input: input.clone(),
            model: None,
            agent_id: None,
            subagent_type: None,
            task_description: None,
        },
    ))));
    turn.handle(DriverEvent::ToolStart(ToolStart {
        id: "own".into(),
        name,
        kind,
        input: input.clone(),
    }));
    assert_eq!(calls.said("own"), Some((agent_tools::OPEN, input)));
    assert_eq!(calls.said("its"), None);
}

#[test]
fn a_card_that_is_left_out_is_logged_without_its_title() {
    let (_dir, app, turn) = new_turn();
    let item = serde_json::json!({"kind": "image", "title": "Quittenbaum",
        "media_type": "image/bmp", "data": "aGk="});
    let item = serde_json::from_value(item).unwrap();
    let (project, message) = (turn.project_id, turn.node.parent_id);
    let state = clerse_protocol::ViewState::Open;
    let card = (app.store.insert_view(project, None, message, state, item)).unwrap();
    let mut prompt = prompt();
    crate::log::take_said();
    let (_, left_out) = turn.link_again(&mut prompt).unwrap();
    assert_eq!(left_out[0].name, "Quittenbaum");
    let (message, card) = (message.unwrap(), card.id);
    let line = format!("clerse-daemon: node {message}: View {card} left out");
    assert_eq!(crate::log::take_said(), [line]);
}

#[test]
fn a_failed_reply_is_logged_with_its_reason_and_not_with_the_words_of_its_cli() {
    for (reason, said) in [
        (EndReason::Crashed, "Crashed"),
        (EndReason::CliError, "CliError"),
        (EndReason::SpawnFailed, "SpawnFailed: Quittenbaum"),
        (EndReason::Internal, "Internal: Quittenbaum"),
        (EndReason::NotSaved, "NotSaved: Quittenbaum"),
    ] {
        let (_dir, _app, mut turn) = new_turn();
        crate::log::take_said();
        turn.fail(reason, "Quittenbaum".into());
        let line = format!(
            "clerse-daemon: turn for node {} failed: {said}",
            turn.node.id
        );
        assert_eq!(crate::log::take_said(), [line]);
        assert_eq!(turn.node.content.error.as_deref(), Some("Quittenbaum"));
    }
}

#[tokio::test]
async fn a_warning_during_a_reply_names_it_in_the_log() {
    let (_dir, _app, mut turn) = new_turn();
    crate::log::take_said();
    turn.handle(DriverEvent::Warning("Codex warned".into()));
    let line = format!("clerse-daemon: warn: node {}: Codex warned", turn.node.id);
    assert_eq!(crate::log::take_said(), [line]);
}

#[tokio::test]
async fn a_reply_whose_cli_died_is_logged_with_its_signal_and_not_its_last_words() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, _app, mut turn) = new_turn();
    let bin = dir.path().join("claude.sh");
    std::fs::write(&bin, "#!/bin/sh\necho Quittenbaum >&2\nkill -9 $$\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    turn.setup.cli.bin = bin;
    crate::log::take_said();
    turn.run_once(None, &Origin::New, &prompt()).await;
    let error = turn.node.content.error.clone().unwrap();
    assert!(error.contains("Quittenbaum"), "the chat shows it: {error}");
    let line = format!(
        "clerse-daemon: turn for node {} failed: Crashed: claude ended (signal: 9 (SIGKILL))",
        turn.node.id
    );
    let said = crate::log::take_said();
    assert!(said.contains(&line), "{said:?}");
    assert!(!said.concat().contains("Quittenbaum"), "{said:?}");
}

#[tokio::test]
async fn a_reply_that_its_cli_ends_as_failed_is_logged_with_reason_and_status_and_no_words() {
    for (api_status, log, said) in [
        (Some(529), None, " (api_status 529)"),
        (Some(529), Some("no room"), " (api_status 529): no room"),
        (None, Some("no room"), ": no room"),
        (None, None, ""),
    ] {
        let (_dir, _app, mut turn) = new_turn();
        crate::log::take_said();
        turn.handle(ended(End::Failed {
            reason: EndReason::Overloaded,
            api_status,
            message: "Quittenbaum".into(),
            log: log.map(str::to_owned),
        }));
        let id = turn.node.id;
        let line = format!("clerse-daemon: turn for node {id} failed: Overloaded{said}");
        assert_eq!(crate::log::take_said(), [line]);
        assert_eq!(turn.node.content.error.as_deref(), Some("Quittenbaum"));
    }
}

#[tokio::test]
async fn a_reply_that_was_stopped_or_is_tried_again_is_not_logged_as_failed() {
    for end in [End::Interrupted, End::SessionGone, End::Completed] {
        let (_dir, _app, mut turn) = new_turn();
        turn.retry = Some(Retry::Text(Told::just(PromptText::own("again"))));
        crate::log::take_said();
        turn.handle(ended(end));
        let said = crate::log::take_said().concat();
        assert!(!said.contains("failed"), "{said}");
    }
}

#[test]
fn a_stopped_reply_that_may_still_run_says_so_in_the_log() {
    for (may_run, said) in [
        (Some("it may still run"), "CliError: it may still run"),
        (None, "Cancelled"),
    ] {
        let (_dir, _app, mut turn) = new_turn();
        crate::log::take_said();
        turn.end_stopped(may_run);
        let id = turn.node.id;
        let line = format!("clerse-daemon: turn for node {id} failed: {said}");
        assert_eq!(crate::log::take_said(), [line]);
        let shown = may_run.unwrap_or("cancelled");
        assert_eq!(turn.node.content.error.as_deref(), Some(shown));
    }
}

#[tokio::test]
async fn a_reply_whose_session_and_chat_are_gone_says_so_in_the_log() {
    let (dir, _app, mut turn) = new_turn();
    let db = rusqlite::Connection::open(dir.path().join("clerse.db")).unwrap();
    let broken = "UPDATE nodes SET content_json = '1' WHERE id = ?1";
    db.execute(broken, [turn.chat_root]).unwrap();
    turn.setup.cli.bin = "/nowhere/claude".into();
    turn.node.parent_id = None;
    turn.retry = Some(Retry::History {
        last: turn.chat_root,
        root: PathBuf::new(),
        account: 1,
        prompt: PromptText::own("again"),
    });
    let (session, script) = script::session(1);
    script.says.send(ended(End::SessionGone)).unwrap();
    let whose = Parked {
        tip: 7,
        project_id: turn.project_id,
        chat_root: turn.chat_root,
        setup: turn.setup.clone(),
    };
    pool::park(&turn.app, whose, parked(&turn, session));
    turn.reuse = Some(Reuse {
        tip: 7,
        stopped: None,
    });
    crate::log::take_said();
    turn.run_turn(Origin::New, prompt()).await;
    let line = format!(
        "clerse-daemon: turn for node {} failed: CliError: its session is gone, and the chat \
         could not be read",
        turn.node.id
    );
    let said = crate::log::take_said();
    assert!(said.contains(&line), "{said:?}");
}

#[tokio::test]
async fn a_cli_that_is_not_started_says_why_in_the_log() {
    for (driver, folder_changed, why) in [
        (
            Driver::Claude,
            true,
            "the folder's Claude settings changed before this start",
        ),
        (
            Driver::Antigravity,
            true,
            "the folder's files for Antigravity changed before this start",
        ),
        (
            Driver::Antigravity,
            false,
            "Antigravity cannot be used for this",
        ),
    ] {
        let (dir, _app, mut turn) = new_turn();
        turn.setup.cli.driver = driver;
        turn.setup.cli.bin = "/nowhere/cli".into();
        if folder_changed {
            turn.setup.folders = Folders::unread(dir.path());
        } else {
            turn.setup.purpose = Purpose::Aside;
        }
        crate::log::take_said();
        turn.run_once(None, &Origin::New, &prompt()).await;
        let id = turn.node.id;
        let line = format!("clerse-daemon: turn for node {id} failed: CliError: {why}");
        assert_eq!(crate::log::take_said(), [line]);
    }
}

fn about_failures() -> Vec<String> {
    let mut said = crate::log::take_said();
    said.retain(|line| line.contains("warn:") || line.contains("failed"));
    said
}

#[tokio::test]
async fn a_mode_that_was_not_picked_is_logged_without_its_name() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, _app, mut turn) = new_turn();
    let bin = dir.path().join("agy");
    let agy = r#"#!/bin/sh
while read -r line; do
    id=$(echo "$line" | grep -oE '"id":[0-9]+' | head -n 1)
    case "$line" in
        *'"initialize"'*)
            result='{"protocolVersion":1,"agentInfo":{"version":"1.6.0"},"agentCapabilities":{}}' ;;
        *'"session/prompt"'*)
            echo '{"method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"current_mode_update","currentModeId":"Quittenbaum"}}}'
            continue ;;
        *)
            result='{"sessionId":"s","configOptions":[{"id":"mode","category":"mode","currentValue":"auto"}]}' ;;
    esac
    echo "{$id,\"result\":$result}"
done
"#;
    std::fs::write(&bin, agy).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    turn.setup.cli.bin = bin;
    turn.setup.cli.driver = Driver::Antigravity;
    crate::log::take_said();
    turn.run_once(None, &Origin::New, &prompt()).await;
    let error = turn.node.content.error.clone().unwrap();
    assert!(error.contains("Quittenbaum"), "the chat shows it: {error}");
    let line = format!(
        "clerse-daemon: turn for node {} failed: CliError: Antigravity went into a mode that was \
         not picked",
        turn.node.id
    );
    let said = about_failures();
    assert_eq!(said, [line]);
    assert!(!said.concat().contains("Quittenbaum"), "{said:?}");
}

#[tokio::test]
async fn an_antigravity_that_fails_without_a_reason_is_logged() {
    use std::os::unix::fs::PermissionsExt;
    let silent = "Antigravity failed and did not say why";
    for (message, shown, why) in [
        ("", silent, ": Antigravity failed and did not say why"),
        ("Quittenbaum", "Quittenbaum", ""),
    ] {
        let (dir, _app, mut turn) = new_turn();
        let bin = dir.path().join("agy");
        let agy = r#"#!/bin/sh
while read -r line; do
    id=$(echo "$line" | grep -oE '"id":[0-9]+' | head -n 1)
    case "$line" in
        *'"initialize"'*)
            says='"result":{"protocolVersion":1,"agentInfo":{"version":"1.6.0"},"agentCapabilities":{}}' ;;
        *'"session/prompt"'*)
            says='"error":{"code":-32603,"message":"MESSAGE"}' ;;
        *)
            says='"result":{"sessionId":"s","configOptions":[{"id":"mode","category":"mode","currentValue":"auto"}]}' ;;
    esac
    echo "{$id,$says}"
done
"#;
        std::fs::write(&bin, agy.replace("MESSAGE", message)).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        turn.setup.cli.bin = bin;
        turn.setup.cli.driver = Driver::Antigravity;
        crate::log::take_said();
        turn.run_once(None, &Origin::New, &prompt()).await;
        assert_eq!(turn.node.content.error.as_deref(), Some(shown));
        let id = turn.node.id;
        let line = format!("clerse-daemon: turn for node {id} failed: CliError{why}");
        let said = about_failures();
        assert_eq!(said, [line]);
        assert!(!said.concat().contains("Quittenbaum"), "{said:?}");
    }
}

#[tokio::test]
async fn an_antigravity_that_stops_short_is_logged_with_what_the_chat_shows() {
    use std::os::unix::fs::PermissionsExt;
    for (stop, why) in [
        ("max_tokens", "the reply reached the length limit"),
        (
            "max_turn_requests",
            "the turn reached the limit of requests",
        ),
        ("refusal", "the agent refused to go on"),
    ] {
        let (dir, _app, mut turn) = new_turn();
        let bin = dir.path().join("agy");
        let agy = r#"#!/bin/sh
while read -r line; do
    id=$(echo "$line" | grep -oE '"id":[0-9]+' | head -n 1)
    case "$line" in
        *'"initialize"'*)
            result='{"protocolVersion":1,"agentInfo":{"version":"1.6.0"},"agentCapabilities":{}}' ;;
        *'"session/prompt"'*)
            result='{"stopReason":"STOP"}' ;;
        *)
            result='{"sessionId":"s","configOptions":[{"id":"mode","category":"mode","currentValue":"auto"}]}' ;;
    esac
    echo "{$id,\"result\":$result}"
done
"#;
        std::fs::write(&bin, agy.replace("STOP", stop)).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        turn.setup.cli.bin = bin;
        turn.setup.cli.driver = Driver::Antigravity;
        crate::log::take_said();
        turn.run_once(None, &Origin::New, &prompt()).await;
        assert_eq!(turn.node.content.error.as_deref(), Some(why));
        let id = turn.node.id;
        let line = format!("clerse-daemon: turn for node {id} failed: CliError: {why}");
        assert_eq!(about_failures(), [line]);
    }
}

#[tokio::test]
async fn a_stopped_reply_that_its_cli_ends_as_failed_is_not_logged_as_failed() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, app, mut turn) = new_turn();
    let bin = dir.path().join("claude.sh");
    let claude = r#"#!/bin/sh
while read -r line; do
    case "$line" in
        *'"interrupt"'*)
            echo '{"type":"result","is_error":true,"result":"","session_id":"s"}' ;;
        *'"user"'*)
            echo '{"type":"system","subtype":"init","session_id":"s","model":"m"}'
            echo '{"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"text","text":"half"}]}}' ;;
    esac
done
"#;
    std::fs::write(&bin, claude).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    turn.setup.cli.bin = bin;
    let (mut events, cancel) = (app.events.subscribe(), turn.cancel.clone());
    let user = async {
        while !matches!(
            events.recv().await.unwrap().1.event,
            Event::AssistantDelta { .. }
        ) {}
        cancel.notify_one();
    };
    let prompt = prompt();
    crate::log::take_said();
    tokio::join!(turn.run_once(None, &Origin::New, &prompt), user);
    assert_eq!(turn.node.content.end, Some(EndReason::Cancelled));
    assert_eq!(turn.node.content.text, "half");
    assert_eq!(about_failures(), [""; 0]);
}

#[tokio::test]
async fn a_reply_whose_session_is_gone_for_good_is_logged_without_words() {
    let (_dir, _app, mut turn) = new_turn();
    turn.retry = None;
    crate::log::take_said();
    turn.turn_end(TurnEnd {
        text: "Quittenbaum".into(),
        ..TurnEnd::without_words(End::SessionGone)
    });
    let id = turn.node.id;
    let line = format!("clerse-daemon: turn for node {id} failed: CliError: its session is gone");
    assert_eq!(crate::log::take_said(), [line]);
    assert_eq!(turn.node.content.error.as_deref(), Some("Quittenbaum"));
}

async fn is_logged_as_not_whole(agents_open: bool, untold: Vec<String>, why: &str) {
    let (_dir, app, mut turn) = new_turn();
    run_by_an_agent(&app, &mut turn);
    let (mut session, script) = script::session(1);
    (session.agents_open, session.untold) = (agents_open, untold);
    script.says.send(completed(false)).unwrap();
    let (idle, prompt) = (parked(&turn, session), prompt());
    crate::log::take_said();
    turn.run_once(Some(idle), &Origin::New, &prompt).await;
    let error = turn.node.content.error.clone().unwrap();
    assert!(error.contains(why), "{error}");
    let id = turn.node.id;
    let line = format!("clerse-daemon: turn for node {id} failed: CliError: {error}");
    assert_eq!(about_failures(), [line]);
}

#[tokio::test]
async fn an_answer_that_lacks_a_report_is_logged_with_the_cause() {
    is_logged_as_not_whole(false, vec!["a".to_owned()], "ended without a report").await;
}

#[tokio::test(start_paused = true)]
async fn an_answer_whose_agents_went_silent_is_logged_with_the_cause() {
    is_logged_as_not_whole(true, vec![], "gave no sign for an hour").await;
}
