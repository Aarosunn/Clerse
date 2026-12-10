//! The subagent strip in the model: one read per chat, events, and what a click sends (nothing).

use super::*;
use crate::chat::agents::AgentHit;
use clerse_protocol::{Subagent, SubagentStatus};

fn agent(id: &str, status: SubagentStatus) -> Subagent {
    Subagent {
        tool_use_id: id.into(),
        task_id: None,
        node_id: Some(2),
        description: format!("task {id}"),
        subagent_type: None,
        model: None,
        status,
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
    let ask = Call::SubagentList { node_id: 1 };
    assert_eq!(
        m.agents_request(3),
        Some(ask.clone()),
        "from a branch window"
    );
    assert_eq!(m.agents_request(2), None, "once per chat");
    assert_eq!(m.agents_strip(1, 0), None, "no agent, no strip");
    m.on_response(&ask, Ok(json!([agent("a", SubagentStatus::Running)])));
    assert_eq!(m.agents_strip(1, 0).unwrap().summary, "1 agent · 1 running");
    m.apply(Event::SubagentUpdated {
        chat_root: 1,
        node_id: Some(2),
        agent: agent("a", SubagentStatus::Done),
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
    m.apply(Event::SubagentUpdated {
        chat_root: 1,
        node_id: None,
        agent: agent("a", SubagentStatus::Running),
    });
    assert!(m.ticks(t, t), "its elapsed time counts up");
    m.agents_hit(3, AgentHit::Bar);
    assert!(m.agents_strip(1, 0).unwrap().panel.is_some());
    m.agents_quiet();
    assert!(m.agents_strip(1, 0).unwrap().panel.is_none());
    m.apply(Event::SubagentUpdated {
        chat_root: 1,
        node_id: None,
        agent: agent("a", SubagentStatus::Done),
    });
    assert!(!m.ticks(t, t));
}

#[test]
fn another_project_forgets_the_strips_and_reads_them_again_on_return() {
    let mut m = model();
    m.projects.push(project(7, "b"));
    let ask = Call::SubagentList { node_id: 1 };
    assert_eq!(m.agents_request(2), Some(ask.clone()));
    m.on_response(&ask, Ok(json!([agent("a", SubagentStatus::Running)])));
    let t = 1_000_000;
    assert!(m.ticks(t, t));
    let nodes = m.nodes.clone();
    m.open_project(7);
    assert!(
        !m.ticks(t, t),
        "the left project's running agent no longer ticks"
    );
    // A late event of the project left behind is not kept.
    m.apply(Event::SubagentUpdated {
        chat_root: 1,
        node_id: None,
        agent: agent("a", SubagentStatus::Running),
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
    let ask = Call::SubagentList { node_id: 1 };
    assert_eq!(m.agents_request(2), Some(ask.clone()));
    m.open_project(7);
    m.on_response(&ask, Ok(json!([agent("a", SubagentStatus::Running)])));
    let t = 1_000_000;
    assert!(!m.ticks(t, t), "no running agent of the left project");
    assert_eq!(m.agents_strip(1, 0), None);
}
