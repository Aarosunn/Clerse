use super::*;
use clerse_protocol::{Agent, AgentStatus};

fn agent(id: &str, status: AgentStatus) -> Agent {
    Agent {
        id: id.as_bytes()[0].into(),
        project_id: 1,
        chat_id: 1,
        parent_node_id: 2,
        parent_agent_id: None,
        tool_call_id: id.into(),
        child_node_id: None,
        reply_node_id: None,
        description: format!("task {id}"),
        agent_type: None,
        model: None,
        account_id: None,
        effort: None,
        status,
        stuck: None,
        asks_folder: false,
        asks_about: None,
        tool_call_count: 0,
        recent_tools: vec![],
        steps: vec![],
        answer: None,
        started_at: 1,
        ended_at: None,
        quiet_since: None,
    }
}

#[test]
fn the_list_is_asked_by_the_chat_root_and_events_keep_it() {
    let mut m = model();
    let ask = Call::AgentList { node_id: 1 };
    assert_eq!(
        m.agents_request(3),
        Some(ask.clone()),
        "from a branch window"
    );
    assert_eq!(m.agents_request(2), None, "once per chat");
    assert!(m.agents_of(1).is_empty());
    m.on_response(&ask, Ok(json!([agent("a", AgentStatus::Running)])));
    assert_eq!(m.agents_of(1)[0].status, AgentStatus::Running);
    m.apply(Event::AgentUpdated {
        agent: agent("a", AgentStatus::Done),
    });
    assert_eq!(m.agents_of(1)[0].status, AgentStatus::Done);
    m.on_disconnected("gone");
    assert_eq!(m.agents_request(3), None, "not while disconnected");
    connect_again(&mut m);
    assert_eq!(m.agents_of(1).len(), 1);
    assert_eq!(m.agents_request(3), Some(ask));
    assert_eq!(m.agents_request(99), None, "an unknown node has no chat");
}

#[test]
fn a_running_agent_keeps_the_clock_ticking() {
    let mut m = model();
    let t = 1_000_000;
    assert!(!m.ticks(t, t));
    m.apply(Event::AgentUpdated {
        agent: agent("a", AgentStatus::Running),
    });
    assert!(m.ticks(t, t), "its elapsed time counts up");
    m.apply(Event::AgentUpdated {
        agent: agent("a", AgentStatus::Done),
    });
    assert!(!m.ticks(t, t));
}

#[test]
fn another_project_forgets_the_agents_and_reads_them_again_on_return() {
    let mut m = model();
    m.projects.push(project(7, "b"));
    let ask = Call::AgentList { node_id: 1 };
    assert_eq!(m.agents_request(2), Some(ask.clone()));
    m.on_response(&ask, Ok(json!([agent("a", AgentStatus::Running)])));
    let t = 1_000_000;
    assert!(m.ticks(t, t));
    let nodes = m.nodes.clone();
    m.open_project(7);
    assert!(
        !m.ticks(t, t),
        "the left project's running agent no longer ticks"
    );
    m.apply(Event::AgentUpdated {
        agent: agent("a", AgentStatus::Running),
    });
    assert!(!m.ticks(t, t));
    m.open_project(1);
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    assert_eq!(m.agents_request(2), Some(ask), "read again on return");
}

#[test]
fn a_late_list_answer_of_the_project_left_behind_is_not_kept() {
    let mut m = model();
    m.projects.push(project(7, "b"));
    let ask = Call::AgentList { node_id: 1 };
    assert_eq!(m.agents_request(2), Some(ask.clone()));
    m.open_project(7);
    m.on_response(&ask, Ok(json!([agent("a", AgentStatus::Running)])));
    let t = 1_000_000;
    assert!(!m.ticks(t, t), "no running agent of the left project");
    assert!(m.agents_of(1).is_empty());
}

#[test]
fn an_agents_own_chat_is_kept_while_its_window_is_open() {
    let mut m = model();
    let own = |id, parent, role| {
        let mut n = node(id, parent, role);
        n.content.agent_id = Some(9);
        n
    };
    let (task, mut run) = (
        own(50, None, Role::User),
        own(51, Some(50), Role::Assistant),
    );
    run.status = NodeStatus::Streaming;
    let says = |text: &str| Event::AssistantDelta {
        node_id: 51,
        text: text.into(),
        offset: None,
    };
    let (nodes, selected) = (m.nodes.clone(), m.selected);
    m.apply(Event::NodeCreated { node: task.clone() });
    m.apply(Event::NodeCreated { node: run.clone() });
    m.apply(says("lost"));
    assert_eq!(
        (&m.nodes, m.selected),
        (&nodes, selected),
        "no chat of the canvas"
    );
    assert!(m.agent_chat(9).is_empty(), "nobody looks");

    let ask = Call::AgentNodes { agent_id: 9 };
    assert_eq!(m.agent_chat_open(9), Some(ask.clone()));
    assert_eq!(m.agent_chat_open(9), None, "once");
    run.content.text = "I ".into();
    m.on_response(&ask, Ok(json!([task, run])));
    m.apply(says("look"));
    assert_eq!(m.agent_chat(9)[1].content.text, "I look");
    m.apply(Event::ToolUse {
        node_id: 51,
        id: "t".into(),
        name: "Read".into(),
        kind: ToolKind::Read,
        input: json!({}),
        started_at: None,
        text_offset: None,
    });
    run.status = NodeStatus::Done;
    assert_eq!(m.agent_chat(9)[1].content.tools.len(), 1);
    m.apply(Event::NodeUpdated { node: run });
    assert_eq!(m.agent_chat(9)[1].status, NodeStatus::Done);

    m.on_disconnected("gone");
    assert_eq!(m.agent_chat_open(9), None);
    connect_again(&mut m);
    assert_eq!(m.agent_chat(9).len(), 2);
    assert_eq!(m.agent_chat_open(9), Some(ask.clone()));

    m.agent_chats_keep(&[]);
    m.on_response(&ask, Ok(json!([task])));
    assert!(m.agent_chat(9).is_empty(), "a late answer is for nobody");
}

#[test]
fn a_helper_on_another_canvas_is_known_there_after_a_reconnect() {
    let mut m = model();
    let two = json!([project(1, "a"), project(2, "b")]);
    m.on_response(&Call::ProjectList {}, Ok(two.clone()));
    let mut reply = node(11, Some(10), Role::Assistant);
    reply.content.tools = serde_json::from_value(json!([
        {"id": "h", "name": "Start an agent", "kind": "agent", "input": {}, "result": "{}"},
    ]))
    .unwrap();
    let nodes = json!([node(10, None, Role::User), reply]);
    let listed = Call::NodeList { project_id: 2 };
    let ask = Call::AgentList { node_id: 10 };
    m.on_disconnected("gone");
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(two));
    let asked = m.on_response(&listed, Ok(nodes));
    assert_eq!(asked, std::slice::from_ref(&ask));
    let since = |m: &Model| m.activity.get(&2).copied().flatten();
    assert_eq!(since(&m), None);
    let of = |status, started_at| Agent {
        project_id: 2,
        chat_id: 10,
        account_id: Some(1),
        started_at,
        ..agent("h", status)
    };
    let list = [
        of(AgentStatus::Done, 3),
        of(AgentStatus::Running, 7),
        of(AgentStatus::Running, 5),
    ];
    m.on_response(&ask, Ok(json!(list)));
    assert_eq!(since(&m), Some(5));
    m.apply(Event::ProjectActivity {
        project_id: 2,
        running_since: None,
    });
    m.on_response(&ask, Ok(json!(list)));
    assert_eq!(since(&m), None, "what the daemon said since stands");
}

fn starts_a_helper(mut reply: Node) -> Node {
    reply.content.tools = serde_json::from_value(json!([
        {"id": "h", "name": "Start an agent", "kind": "agent", "input": {}, "result": "{}"},
    ]))
    .unwrap();
    reply
}

fn asked_for_helpers(calls: &[Call]) -> Vec<Call> {
    (calls.iter())
        .filter(|c| matches!(c, Call::AgentList { .. }))
        .cloned()
        .collect()
}

#[test]
fn a_closed_chat_of_the_open_canvas_is_asked_for_its_helpers_after_a_reconnect() {
    let mut m = model();
    let mut closed = node(10, None, Role::User);
    closed.content.off_canvas = true;
    let nodes = json!([
        closed,
        starts_a_helper(node(11, Some(10), Role::Assistant)),
        node(12, Some(11), Role::User),
        starts_a_helper(node(13, Some(12), Role::Assistant)),
        node(20, None, Role::User),
        starts_a_helper(node(21, Some(20), Role::Assistant)),
    ]);
    let listed = Call::NodeList { project_id: 1 };
    let ask = Call::AgentList { node_id: 10 };
    let of = |status| Agent {
        chat_id: 10,
        parent_node_id: 11,
        account_id: Some(1),
        ..agent("h", status)
    };
    let working = |m: &Model| m.menu_live(0).helpers.work;
    m.on_response(&listed, Ok(nodes.clone()));
    m.on_response(&ask, Ok(json!([of(AgentStatus::Running)])));
    assert_eq!(working(&m), 1);

    m.on_disconnected("gone");
    connect_again(&mut m);
    let of_window = Some(Call::AgentList { node_id: 20 });
    assert_eq!(m.agents_request(21), of_window, "its window asks first");
    let asked = m.on_response(&listed, Ok(nodes));
    assert_eq!(asked_for_helpers(&asked), std::slice::from_ref(&ask));
    assert_eq!(m.agents_request(11), None, "opened again, it asks no more");
    m.on_response(&ask, Ok(json!([of(AgentStatus::Done)])));
    assert_eq!(working(&m), 0);
}

#[test]
fn a_chat_that_never_started_a_helper_is_not_asked_for_one() {
    let mut m = model();
    m.on_disconnected("gone");
    connect_again(&mut m);
    let nodes = m.nodes.clone();
    let asked = m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    assert_eq!(asked_for_helpers(&asked), []);
}

#[test]
fn a_chat_whose_every_start_of_a_helper_was_refused_is_not_asked() {
    use clerse_protocol::ToolStop;
    let asked_after = |starts: &[(bool, Option<ToolStop>)]| {
        let mut m = model();
        let mut closed = node(10, None, Role::User);
        closed.content.off_canvas = true;
        let mut nodes = vec![closed];
        for (i, &(is_error, stopped)) in starts.iter().enumerate() {
            let id = 11 + i as NodeId;
            let mut reply = starts_a_helper(node(id, Some(id - 1), Role::Assistant));
            reply.content.tools[0].is_error = is_error;
            reply.content.tools[0].stopped = stopped;
            nodes.push(reply);
        }
        m.on_disconnected("gone");
        connect_again(&mut m);
        asked_for_helpers(&m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes))))
    };
    let ask = [Call::AgentList { node_id: 10 }];
    let (refused, started) = ((true, None), (false, None));
    assert_eq!(asked_after(&[refused]), [], "the limit was reached");
    assert_eq!(asked_after(&[(true, Some(ToolStop::BeforeRun))]), []);
    assert_eq!(asked_after(&[(true, Some(ToolStop::DuringRun))]), ask);
    assert_eq!(asked_after(&[refused, started]), ask);
    assert_eq!(asked_after(&[started, refused]), ask);
}

#[test]
fn a_chat_is_asked_for_a_helper_only_when_its_start_was_let_through() {
    use clerse_protocol::{PermissionOutcome as Outcome, ToolPermission};
    let asked_after = |outcome: Outcome, result: Option<&str>| {
        let mut m = model();
        let mut closed = node(10, None, Role::User);
        closed.content.off_canvas = true;
        let mut reply = starts_a_helper(node(11, Some(10), Role::Assistant));
        reply.status = NodeStatus::Error;
        let start = &mut reply.content.tools[0];
        start.result = result.map(str::to_owned);
        start.permission = Some(ToolPermission {
            outcome,
            requested_at: 1,
            resolved_at: None,
            message: None,
        });
        m.on_disconnected("gone");
        connect_again(&mut m);
        let nodes = json!([closed, reply]);
        asked_for_helpers(&m.on_response(&Call::NodeList { project_id: 1 }, Ok(nodes)))
    };
    let ask = [Call::AgentList { node_id: 10 }];
    let over_first = asked_after(Outcome::Cancelled, None);
    assert_eq!(over_first, [], "the daemon went before the user answered");
    assert_eq!(asked_after(Outcome::Pending, None), []);
    for no in [Outcome::Denied, Outcome::Deferred, Outcome::TimedOut] {
        assert_eq!(asked_after(no, None), [], "{no:?}");
        assert_eq!(asked_after(no, Some("declined")), [], "{no:?}");
    }
    assert_eq!(asked_after(Outcome::Allowed, None), ask, "it may have run");
    assert_eq!(asked_after(Outcome::Allowed, Some("{}")), ask);
}
