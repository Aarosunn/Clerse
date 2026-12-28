use super::*;
use crate::data::store::Store;
use clerse_protocol::{NodeStatus, Role, TaskStatus};

#[test]
fn an_agents_answer_is_the_first_line_of_its_last_words() {
    let said = |text: &str, calls: &[u32]| {
        let reply = NodeContent {
            text: text.into(),
            tools: (calls.iter())
                .map(|&at| ToolCall {
                    text_offset: Some(at),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        in_short(AgentStatus::Done, last_said(&reply), None)
    };
    let is = |s: &str| Some(s.to_owned());
    assert_eq!(said("Let me see.\n\nThree.\nMore", &[4, 11]), is("Three."));
    assert_eq!(said("One.\n\nTwo.", &[]), is("One."));
    assert_eq!(said("Let me see.\n\nWriting", &[11, 20, 20]), is("Writing"));
    assert_eq!(said(" \n", &[0]), None);
    let long = said(&"word ".repeat(100), &[]).unwrap();
    assert!(long.chars().count() <= MAX_LINE_CHARS && long.ends_with('…'));
}
use serde_json::json;

fn turn() -> TurnAgents {
    TurnAgents::new(1, 20)
}

#[test]
fn what_an_agent_of_a_background_agent_asks_is_its_own_and_outlives_the_turn() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(Store::open(&dir.path().join("clerse.db")).unwrap());
    let p = app.store.add_project("/tmp/nested", "demo").unwrap().id;
    let reply = (app.store)
        .insert_node(
            p,
            None,
            Role::Assistant,
            NodeStatus::Done,
            Default::default(),
        )
        .unwrap()
        .id;
    let mut c = TurnAgents::new(p, reply);
    let outer = c.on_spawn("a", &json!({"description": "outer"}), 1);
    c.publish(&app, outer);
    let started = |call: &str, task: &str, background| {
        AgentLine::Started(TaskStartedLine {
            task_id: Some(task.into()),
            tool_use_id: Some(call.into()),
            description: None,
            subagent_type: None,
            task_type: Some("local_agent".into()),
            background,
        })
    };
    let makes = |by: &str, id: &str, name: &str, kind, input| {
        AgentLine::ToolUse(Box::new(SubagentToolUseLine {
            parent_tool_use_id: by.into(),
            tool_use_id: id.into(),
            name: name.into(),
            kind,
            input,
            model: None,
            agent_id: None,
            subagent_type: None,
            task_description: None,
        }))
    };
    for line in [
        started("a", "task-a", true),
        makes(
            "a",
            "b",
            "Agent",
            ToolKind::Agent,
            json!({"description": "inner"}),
        ),
        started("b", "task-b", false),
        makes(
            "b",
            "t",
            "Bash",
            ToolKind::Command,
            json!({"command": "ls"}),
        ),
    ] {
        c.on_event(&app, line, Path::new("/tmp/nested"), None);
    }
    let inner = c.by_call["b"].agent.id;
    assert_ne!(inner, c.by_call["a"].agent.id);
    for over in [false, true] {
        if over {
            c.turn_over(&app, AgentStatus::Done);
        }
        for call in [Some("t"), None] {
            let asks = c.asking(call, Some("task-b"));
            assert_eq!(asks, Some((inner, true)), "{over} {call:?}");
        }
    }
}

#[test]
fn an_agents_lines_give_its_model_tools_steps_and_end() {
    let mut c = turn();
    let proj = Path::new("/tmp/proj");

    let a = c
        .on_spawn(
            "toolu_1",
            &json!({
                "description": "Read files and report first lines",
                "subagent_type": "general-purpose",
                "model": "haiku"
            }),
            1000,
        )
        .unwrap();
    assert_eq!(a.status, AgentStatus::Running);
    assert_eq!(a.description, "Read files and report first lines");
    assert_eq!(a.model.as_deref(), Some("haiku"));
    assert_eq!(a.started_at, 1000);
    assert_eq!(a.ended_at, None);

    let a = c
        .on_task_started(
            &TaskStartedLine {
                task_id: Some("a9c".into()),
                tool_use_id: Some("toolu_1".into()),
                description: Some("Read files and report first lines".into()),
                subagent_type: Some("general-purpose".into()),
                task_type: Some("local_agent".into()),
                background: false,
            },
            1010,
        )
        .unwrap();
    assert_eq!(a.tool_call_id, "toolu_1");
    assert_eq!(c.by_call["toolu_1"].native_id.as_deref(), Some("a9c"));

    let a = c
        .on_task_progress(&TaskProgressLine {
            task_id: Some("a9c".into()),
            tool_use_id: Some("toolu_1".into()),
            description: Some("Reading a.txt".into()),
            subagent_type: Some("general-purpose".into()),
            tool_uses: Some(1),
        })
        .unwrap();
    assert_eq!(a.description, "Read files and report first lines");
    assert_eq!(a.tool_call_count, 1);

    for (i, (tid, name, input)) in [
        ("t1", "Glob", json!({"pattern": "*"})),
        ("t2", "Read", json!({"file_path": "/tmp/proj/a.txt"})),
        ("t3", "Read", json!({"file_path": "/tmp/proj/b.txt"})),
        (
            "t4",
            "TaskCreate",
            json!({"subject": "read files", "description": "Read a and b"}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let a = c
            .on_subagent_tool_use(
                &SubagentToolUseLine {
                    parent_tool_use_id: "toolu_1".into(),
                    tool_use_id: tid.into(),
                    name: name.into(),
                    kind: ToolKind::Other,
                    input,
                    model: Some("claude-haiku-5-5".into()),
                    agent_id: Some("a9c".into()),
                    subagent_type: Some("general-purpose".into()),
                    task_description: Some("Read files and report first lines".into()),
                },
                Some(proj),
                1100 + i as i64 * 100,
            )
            .unwrap();
        assert_eq!(a.model.as_deref(), Some("claude-haiku-5-5"));
        assert_eq!(a.tool_call_count, (i + 1) as u32);
    }

    let a = c
        .on_subagent_tool_result(&SubagentToolResultLine {
            parent_tool_use_id: "toolu_1".into(),
            tool_use_id: "t4".into(),
            content: "Task #1 created successfully: read files".into(),
            whole: None,
            is_error: false,
            stopped: None,
            files: vec![],
        })
        .unwrap();
    assert_eq!(a.steps.len(), 1);
    assert_eq!(a.steps[0].subject, "read files");
    assert_eq!(a.steps[0].status, TaskStatus::Pending);
    assert_eq!(
        a.recent_tools,
        vec!["TaskCreate read files", "Read b.txt", "Read a.txt"]
    );

    let a = c.on_task_updated("a9c", Some("completed"), 5000).unwrap();
    assert_eq!(a.status, AgentStatus::Done);
    assert_eq!(a.ended_at, Some(5000));

    assert!(
        c.on_task_notification(
            &TaskNotificationLine {
                task_id: Some("a9c".into()),
                tool_use_id: Some("toolu_1".into()),
                status: Some("completed".into()),
                tool_uses: Some(6),
            },
            5010,
        )
        .is_some()
    );
    assert_eq!(c.by_call.len(), 1);
    let a = &c.by_call["toolu_1"].agent;
    assert_eq!((a.tool_call_count, a.ended_at), (6, Some(5000)));

    assert_eq!(c.asking(Some("t2"), None), None, "not stored yet");
    c.by_call.get_mut("toolu_1").unwrap().agent.id = 7;
    assert_eq!(c.asking(Some("t2"), None), Some((7, false)));
    assert_eq!(c.asking(Some("new"), Some("a9c")), Some((7, false)));
    assert_eq!(c.asking(Some("toolu_1"), None), None, "the reply's own");
    assert!(c.made("t2") && !c.made("toolu_1"));
}

#[test]
fn a_background_shell_is_no_agent() {
    let mut c = turn();
    assert!(
        c.on_task_started(
            &TaskStartedLine {
                task_id: Some("b5se2fl1m".into()),
                tool_use_id: Some("toolu_bash".into()),
                description: Some("sleep 8".into()),
                subagent_type: None,
                task_type: Some("local_bash".into()),
                background: false,
            },
            1000,
        )
        .is_none()
    );
    assert!(
        c.on_task_notification(
            &TaskNotificationLine {
                task_id: Some("b5se2fl1m".into()),
                tool_use_id: Some("toolu_bash".into()),
                status: Some("completed".into()),
                tool_uses: None,
            },
            2000,
        )
        .is_none()
    );
    assert!(c.by_call.is_empty());
}

#[test]
fn agents_are_stored_and_end_with_their_turn_or_the_daemon() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("clerse.db");
    let app = App::for_test(Store::open(&db).unwrap());
    let p = app.store.add_project("/tmp/agents", "demo").unwrap().id;
    let node = |parent, role| {
        let status = NodeStatus::Done;
        (app.store
            .insert_node(p, parent, role, status, Default::default()))
        .unwrap()
        .id
    };
    let chat = node(None, Role::User);
    let (one, two) = (
        node(Some(chat), Role::Assistant),
        node(Some(chat), Role::Assistant),
    );
    let spawn = |reply, call: &str| {
        let mut c = TurnAgents::new(p, reply);
        let input = json!({"description": call, "model": "haiku"});
        let a = c.on_spawn(call, &input, 1000);
        c.publish(&app, a);
        c
    };
    let (mut a, mut b) = (spawn(one, "a"), spawn(two, "b"));
    let done = b.on_spawn_tool_result("b", &CallOver::Done, 1500);
    b.publish(&app, done);

    a.settle(&app, AgentStatus::Failed);
    let late = a.on_spawn_tool_result("a", &CallOver::Done, 1600);
    a.publish(&app, late);
    let mut stopped = spawn(two, "s");
    let cut = CallOver::of(true, Some(ToolStop::DuringRun), "");
    let agent = stopped.on_spawn_tool_result("s", &cut, 1700).unwrap();
    stopped.publish(&app, Some(agent));
    let _running = spawn(two, "c");

    let got = |list: Vec<Agent>| -> Vec<_> {
        (list.into_iter())
            .map(|a| {
                (
                    a.tool_call_id,
                    a.parent_node_id,
                    a.status,
                    a.ended_at.is_some(),
                )
            })
            .collect()
    };
    let mut want = vec![
        ("a".to_owned(), one, AgentStatus::Failed, true),
        ("b".to_owned(), two, AgentStatus::Done, true),
        ("s".to_owned(), two, AgentStatus::Stopped, true),
        ("c".to_owned(), two, AgentStatus::Running, false),
    ];
    let listed = list(&app, two).unwrap();
    assert_eq!(listed[0].model.as_deref(), Some("haiku"));
    assert_eq!(got(listed), want);

    let next = Store::open(&db).unwrap();
    next.end_agents(None, AgentStatus::Stopped, 2000).unwrap();
    (want[3].2, want[3].3) = (AgentStatus::Stopped, true);
    assert_eq!(got(next.agents(chat).unwrap()), want);
}

#[test]
fn an_agents_chat_is_stored_with_its_reply_or_not_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(Store::open(&dir.path().join("clerse.db")).unwrap());
    let p = app.store.add_project("/tmp/whole", "demo").unwrap().id;
    let (role, status) = (Role::Assistant, NodeStatus::Streaming);
    let reply = (app.store)
        .insert_node(p, None, role, status, Default::default())
        .unwrap()
        .id;
    let mut c = TurnAgents::new(p, reply);
    app.store.refuse_replies();
    let a = c.on_spawn("a", &json!({"description": "look"}), 1000);
    c.publish(&app, a);
    let agent = list(&app, reply).unwrap().remove(0);
    assert_eq!(agent.child_node_id, None);
    let db = rusqlite::Connection::open(dir.path().join("clerse.db")).unwrap();
    let nodes = || {
        let count = "SELECT count(*) FROM nodes WHERE agent_id IS NOT NULL";
        db.query_row(count, [], |r| r.get::<_, i64>(0)).unwrap()
    };
    assert_eq!(nodes(), 0, "no task without a reply");
    app.store.take_replies();
    c.settle(&app, AgentStatus::Done);
    let agent = list(&app, reply).unwrap().remove(0);
    let task = app.store.get_node(agent.child_node_id.unwrap()).unwrap();
    assert_eq!(task.unwrap().content.text, "look");
    assert_eq!(nodes(), 2);
}

#[test]
fn an_agent_that_goes_on_after_its_end_runs_again_until_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(Store::open(&dir.path().join("clerse.db")).unwrap());
    let p = app.store.add_project("/tmp/again", "demo").unwrap().id;
    let status = NodeStatus::Done;
    let reply = (app.store)
        .insert_node(p, None, Role::Assistant, status, Default::default())
        .unwrap()
        .id;
    let mut c = TurnAgents::new(p, reply);
    let a = c.on_spawn(
        "a",
        &json!({"description": "look", "prompt": "Look."}),
        1000,
    );
    c.publish(&app, a);
    let run = |c: &TurnAgents| {
        let id = c.by_call["a"].chat.as_ref().unwrap().reply.id;
        app.store.get_node(id).unwrap().unwrap()
    };
    c.on_result(&app, "a", CallOver::Done);
    assert_eq!(run(&c).status, NodeStatus::Done);

    let root = Path::new("/tmp/again");
    let says = |said| AgentLine::Said {
        call: "a".into(),
        said,
    };
    c.on_event(&app, says(Said::BlockEnd), root, None);
    assert_eq!(run(&c).status, NodeStatus::Done, "no news");
    c.on_event(&app, says(Said::Text("still here".into())), root, None);
    let now = run(&c);
    assert_eq!((now.status, now.content.end), (NodeStatus::Streaming, None));
    assert_eq!(list(&app, reply).unwrap()[0].status, AgentStatus::Running);

    let b = AgentLine::Started(TaskStartedLine {
        task_id: Some("t-b".into()),
        tool_use_id: Some("b".into()),
        description: Some("deeper".into()),
        subagent_type: None,
        task_type: Some("local_agent".into()),
        background: false,
    });
    c.on_event(&app, b, root, None);
    assert_eq!(list(&app, reply).unwrap()[1].parent_node_id, reply);
    let call = SubagentToolUseLine {
        parent_tool_use_id: "a".into(),
        tool_use_id: "b".into(),
        name: "Agent".into(),
        kind: ToolKind::Agent,
        input: json!({"prompt": "Look deeper."}),
        model: None,
        agent_id: None,
        subagent_type: None,
        task_description: None,
    };
    c.on_event(&app, AgentLine::ToolUse(Box::new(call)), root, None);
    let b = list(&app, reply).unwrap().remove(1);
    assert_eq!(b.parent_node_id, run(&c).id);
    assert_eq!(nodes(&app, b.id).unwrap()[0].content.text, "Look deeper.");

    c.on_result(&app, "a", CallOver::Failed("it broke".into()));
    let now = run(&c);
    assert_eq!(now.status, NodeStatus::Error);
    assert_eq!(now.content.error.as_deref(), Some("it broke"));
    assert_eq!(now.content.text, "still here");
    let a_id = c.by_call["a"].agent.id;
    let kept = app.store.agent(a_id).unwrap().unwrap();
    assert_eq!(kept.answer.as_deref(), Some("it broke"), "why, not a word");
    c.settle(&app, AgentStatus::Stopped);
    let own = nodes(&app, b.id).unwrap().remove(1);
    assert_eq!(own.content.end, Some(EndReason::Cancelled), "it still ran");
    let own = nodes(&app, a_id).unwrap().remove(1);
    assert_eq!(own.content.error.as_deref(), Some("it broke"));
}

#[test]
fn an_agent_in_the_background_works_on_through_the_next_turn() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(Store::open(&dir.path().join("clerse.db")).unwrap());
    let p = app.store.add_project("/tmp/background", "demo").unwrap().id;
    let reply = || {
        let (role, status) = (Role::Assistant, NodeStatus::Done);
        let node = (app.store).insert_node(p, None, role, status, Default::default());
        node.unwrap().id
    };
    let (one, two) = (reply(), reply());
    let root = Path::new("/tmp/background");
    let says = |call: &str, text: &str| AgentLine::Said {
        call: call.into(),
        said: Said::Text(text.into()),
    };
    let mut c = TurnAgents::new(p, one);
    let start = |c: &mut TurnAgents, call: &str, background| {
        let agent = c.on_spawn(call, &json!({ "description": call }), 1000);
        c.publish(&app, agent);
        let line = AgentLine::Started(TaskStartedLine {
            task_id: Some(format!("t-{call}")),
            tool_use_id: Some(call.into()),
            description: None,
            subagent_type: None,
            task_type: Some("local_agent".into()),
            background,
        });
        c.on_event(&app, line, root, None);
    };
    start(&mut c, "back", true);
    start(&mut c, "front", false);
    c.on_result(&app, "back", CallOver::Done);
    c.turn_over(&app, AgentStatus::Done);
    c.on_event(&app, says("front", "too late"), root, None);
    c.go_on(two);
    start(&mut c, "next", false);
    c.on_event(&app, says("back", "still here"), root, None);
    c.turn_over(&app, AgentStatus::Done);

    let got = |reply| -> Vec<_> {
        let agents = list(&app, reply).unwrap().into_iter();
        let text = |id| nodes(&app, id).unwrap()[1].content.text.clone();
        (agents.map(|a| (a.tool_call_id.clone(), a.status, text(a.id)))).collect()
    };
    let (done, runs) = (AgentStatus::Done, AgentStatus::Running);
    let back = |status| ("back".to_owned(), status, "still here".to_owned());
    let front = ("front".to_owned(), done, String::new());
    assert_eq!(got(one), [back(runs), front.clone()]);
    assert_eq!(got(two), [("next".to_owned(), done, String::new())]);
    c.settle(&app, AgentStatus::Stopped);
    assert_eq!(got(one), [back(AgentStatus::Stopped), front]);
}

#[test]
fn agents_follow_a_branch_that_becomes_a_chat_while_its_turn_runs() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::for_test(Store::open(&dir.path().join("clerse.db")).unwrap());
    let p = app.store.add_project("/tmp/detach", "demo").unwrap().id;
    let node = |parent, role| {
        let status = NodeStatus::Done;
        (app.store
            .insert_node(p, parent, role, status, Default::default()))
        .unwrap()
        .id
    };
    let chat = node(None, Role::User);
    let head = node(Some(node(Some(chat), Role::Assistant)), Role::User);
    let reply = node(Some(head), Role::Assistant);
    let mut c = TurnAgents::new(p, reply);
    let before = c.on_spawn("before", &json!({}), 1000);
    c.publish(&app, before);

    (app.store.clear_window(chat, 1, "", &[], &[head], 0)).unwrap();
    let mut told = app.events.subscribe();
    let after = c.on_spawn("after", &json!({}), 1100);
    c.publish(&app, after);
    let done = c.on_spawn_tool_result("before", &CallOver::Done, 1500);
    c.publish(&app, done);

    let mut next = || loop {
        let (_, event) = told.try_recv().expect("an agent event");
        if let Event::AgentUpdated { agent } = &event.event {
            return agent.clone();
        }
    };
    for call in ["after", "before"] {
        let agent = next();
        assert_eq!((agent.tool_call_id.as_str(), agent.chat_id), (call, head));
    }
    let listed: Vec<_> = (list(&app, reply).unwrap().into_iter())
        .map(|a| a.tool_call_id)
        .collect();
    assert_eq!(listed, ["before", "after"]);
    assert!(app.store.agents(chat).unwrap().is_empty());
}

#[test]
fn format_tool_label_formats_paths_grep_and_bash_concisely() {
    let root = Path::new("/tmp/proj");
    assert_eq!(
        format_tool_label(
            "Read",
            ToolKind::Read,
            &json!({"file_path": "/tmp/proj/src/a.rs"}),
            Some(root)
        ),
        "Read src/a.rs"
    );
    assert_eq!(
        format_tool_label(
            "Grep",
            ToolKind::Search,
            &json!({"pattern": "pending", "path": "/tmp/proj/crates"}),
            Some(root)
        ),
        "Grep \"pending\" in crates"
    );
    assert_eq!(
        format_tool_label(
            "Bash",
            ToolKind::Command,
            &json!({"command": "cargo test\necho done"}),
            Some(root)
        ),
        "Bash cargo test"
    );
    assert_eq!(
        format_tool_label(
            "TaskUpdate",
            ToolKind::Other,
            &json!({"taskId": "1", "status": "completed"}),
            Some(root)
        ),
        "TaskUpdate #1 completed"
    );
}

#[test]
fn a_row_says_what_its_call_is_about() {
    let row = |name: &str, kind, input| format_tool_label(name, kind, &input, Some("/p".as_ref()));
    for (name, kind, input, want) in [
        (
            "NotebookEdit",
            ToolKind::Edit,
            json!({"notebook_path": "/p/a.ipynb", "new_source": "x"}),
            "NotebookEdit a.ipynb",
        ),
        (
            "Glob",
            ToolKind::Search,
            json!({"pattern": "*.rs"}),
            "Glob \"*.rs\"",
        ),
        (
            "WebSearch",
            ToolKind::Web,
            json!({"query": "rust gpui"}),
            "WebSearch rust gpui",
        ),
        (
            "WebFetch",
            ToolKind::Web,
            json!({"url": "https://a.b", "prompt": "Sum up"}),
            "WebFetch https://a.b",
        ),
        (
            "web_search",
            ToolKind::Web,
            json!({"query": "rust", "url": "https://a.b"}),
            "web_search rust",
        ),
        (
            "ToolSearch",
            ToolKind::Other,
            json!({"query": "select:TaskUpdate", "max_results": 1}),
            "ToolSearch select:TaskUpdate",
        ),
        (
            "TaskCreate",
            ToolKind::Other,
            json!({"subject": "read files", "description": "Read a and b"}),
            "TaskCreate read files",
        ),
        (
            "TaskUpdate",
            ToolKind::Other,
            json!({"taskId": 2, "subject": "read more"}),
            "TaskUpdate #2",
        ),
        (
            "Agent",
            ToolKind::Agent,
            json!({"description": "count", "prompt": "Count all"}),
            "Agent count",
        ),
        (
            "AskUserQuestion",
            ToolKind::Question,
            json!({"questions": []}),
            "AskUserQuestion",
        ),
        ("Bash", ToolKind::Command, json!({}), "Bash"),
    ] {
        assert_eq!(row(name, kind, input), want);
    }
}

#[test]
fn a_row_of_an_agent_inside_the_cli_is_worded_by_its_kind() {
    let call = SubagentToolUseLine {
        parent_tool_use_id: "a".into(),
        tool_use_id: "b".into(),
        name: "shell".into(),
        kind: ToolKind::Command,
        input: json!({"command": "cargo test\necho done"}),
        model: None,
        agent_id: None,
        subagent_type: None,
        task_description: None,
    };
    let agent = turn().on_subagent_tool_use(&call, None, 1).unwrap();
    assert_eq!(agent.recent_tools, ["shell cargo test"]);
}
