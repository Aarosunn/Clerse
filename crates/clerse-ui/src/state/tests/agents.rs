//! The subagent strip in the model: one read per chat, events, and what a click sends (nothing).

use super::*;
use crate::chat::agents::AgentHit;
use clerse_protocol::{Agent, AgentStatus};

fn agent(id: &str, status: AgentStatus) -> Agent {
    Agent {
        id: id.as_bytes()[0].into(),
        project_id: 1,
        chat_id: 1,
        parent_node_id: 2,
        tool_call_id: id.into(),
        child_node_id: None,
        description: format!("task {id}"),
        agent_type: None,
        model: None,
        status,
        stuck: None,
        tool_call_count: 0,
        recent_tools: vec![],
        steps: vec![],
        started_at: 1,
        ended_at: None,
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
    assert_eq!(m.agents_strip(1, 0), None, "no agent, no strip");
    m.on_response(&ask, Ok(json!([agent("a", AgentStatus::Running)])));
    assert_eq!(m.agents_strip(1, 0).unwrap().summary, "1 agent · 1 running");
    m.apply(Event::AgentUpdated {
        agent: agent("a", AgentStatus::Done),
    });
    assert_eq!(m.agents_strip(1, 0).unwrap().summary, "1 agent · 0 running");
    // A lost socket: the stored list shows until the new socket's read answers.
    m.on_disconnected("gone");
    assert_eq!(m.agents_request(3), None, "not while disconnected");
    m.on_connected();
    assert!(m.agents_strip(1, 0).is_some());
    assert_eq!(m.agents_request(3), Some(ask));
    assert_eq!(m.agents_request(99), None, "an unknown node has no chat");
}

#[test]
fn a_running_agent_keeps_the_clock_ticking_and_a_click_sends_nothing() {
    let mut m = model();
    let t = 1_000_000;
    assert!(!m.ticks(t, t));
    m.apply(Event::AgentUpdated {
        agent: agent("a", AgentStatus::Running),
    });
    assert!(m.ticks(t, t), "its elapsed time counts up");
    m.agents_hit(3, AgentHit::Bar);
    assert!(m.agents_strip(1, 0).unwrap().panel.is_some());
    m.agents_quiet();
    assert!(m.agents_strip(1, 0).unwrap().panel.is_none());
    m.apply(Event::AgentUpdated {
        agent: agent("a", AgentStatus::Done),
    });
    assert!(!m.ticks(t, t));
}

#[test]
fn another_project_forgets_the_strips_and_reads_them_again_on_return() {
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
    // A late event of the project left behind is not kept.
    m.apply(Event::AgentUpdated {
        agent: agent("a", AgentStatus::Running),
    });
    assert!(!m.ticks(t, t));
    m.open_project(1);
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    assert_eq!(m.agents_request(2), Some(ask), "read again on return");
}

/// R-F2ab: a list answer that arrives after a project switch is for a chat of the project
/// left behind, like a late event: kept, its running agent would tick for good.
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
    assert_eq!(m.agents_strip(1, 0), None);
}

/// What an agent does is kept only while its window is open, and never becomes a chat.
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

    // A lost socket: it shows until it is read again.
    m.on_disconnected("gone");
    assert_eq!(m.agent_chat_open(9), None);
    m.on_connected();
    assert_eq!(m.agent_chat(9).len(), 2);
    assert_eq!(m.agent_chat_open(9), Some(ask.clone()));

    m.agent_chats_keep(&[]);
    m.on_response(&ask, Ok(json!([task])));
    assert!(m.agent_chat(9).is_empty(), "a late answer is for nobody");
}
