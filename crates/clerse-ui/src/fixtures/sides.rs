//! `canvas-agent-tabs`: a chat with four agents, one of which started another, and a branch with one, live but without a daemon
//! (`Workbench::with_model`), its list and its agents window open (`Workbench::show_sides`).

use clerse_protocol::{Agent, AgentStatus, Call, Event, Node, PlanTask, TaskStatus};

use super::derived::*;
use crate::canvas::scene::Scene;
use crate::state::Model;

/// A connected model of them, for a window without a daemon.
pub fn model() -> Model {
    let now = crate::chat::live::unix_ms();
    let started = |id: &str, prompt: &str, result: Option<&str>| clerse_protocol::ToolCall {
        id: id.into(),
        name: "Agent".into(),
        kind: clerse_protocol::ToolKind::Agent,
        input: serde_json::json!({"prompt": prompt}),
        result: result.map(Into::into),
        ..Default::default()
    };
    let mut nodes = vec![
        you(1, None, "Check every place that waits for a permission."),
        agent(2, Some(1), "Four agents are on it: one per question."),
        you(3, Some(2), "Try the same with one shared timer"),
        agent(4, Some(3), "One agent draws it up."),
    ];
    nodes[2].content.branch_head = true;
    nodes[1].content.tools = vec![
        started(
            "a",
            "List every call site that waits for a permission.\n\nGroup them by tool and say which have a deadline.",
            Some(
                "Eleven call sites. **Three** have no deadline:\n\n- `pool.rs`\n- `turn.rs`\n- `btw.rs`",
            ),
        ),
        started(
            "b",
            "Write the tests for a permission that times out.",
            Some("Async agent launched successfully."),
        ),
        started(
            "c",
            "Trace what a restart does to a pending request.",
            Some("Async agent launched successfully."),
        ),
        started("d", "Read the release notes.", None),
    ];
    let task = |subject: &str, status| PlanTask {
        id: subject.into(),
        subject: subject.into(),
        description: String::new(),
        active_form: None,
        status,
    };
    let agent = |id: i64, call: &str, name: &str, status, minutes: i64| Agent {
        id,
        project_id: 1,
        chat_id: 1,
        parent_node_id: if id == 5 { 4 } else { 2 },
        parent_agent_id: None,
        tool_call_id: call.into(),
        child_node_id: None,
        description: name.into(),
        agent_type: None,
        model: Some("claude-haiku-5-5".into()),
        account_id: None,
        effort: None,
        status,
        stuck: None,
        asks_folder: false,
        tool_call_count: 8,
        recent_tools: vec![
            "Edit crates/clerse-daemon/src/permissions.rs".into(),
            "Grep \"timeout\" in crates/clerse-daemon".into(),
            "Read docs/spec/PROTOCOL.md".into(),
        ],
        steps: vec![
            task("Read existing tests", TaskStatus::Completed),
            task("Add a fake clock", TaskStatus::InProgress),
            task("Run the suite", TaskStatus::Pending),
        ],
        answer: None,
        started_at: now - minutes * 60_000,
        ended_at: (status != AgentStatus::Running).then_some(now),
    };
    let mut stuck = agent(3, "c", "Trace the restart path", AgentStatus::Running, 12);
    stuck.stuck = Some("No answer for 5 minutes".into());
    let nested = Agent {
        parent_node_id: 90,
        parent_agent_id: Some(2),
        ..agent(6, "f", "Count the sleeps", AgentStatus::Running, 1)
    };
    let agents = vec![
        agent(1, "a", "Survey permission call sites", AgentStatus::Done, 4),
        agent(2, "b", "Draft timeout tests", AgentStatus::Running, 3),
        stuck,
        agent(4, "d", "Read the notes", AgentStatus::Failed, 1),
        agent(5, "e", "Design one timer", AgentStatus::Running, 2),
        nested,
    ];
    loaded(
        nodes,
        Call::AgentList { node_id: 1 },
        serde_json::json!(agents),
    )
}

/// `canvas-agents-any-model`: the same chat, three of its agents run by the daemon on accounts of their
/// own (`spawn_agent`, ADR 0031).
pub fn any_model() -> Model {
    let mut m = model();
    m.on_response(
        &Call::AccountList {},
        Ok(serde_json::json!(super::accounts())),
    );
    for mut agent in m.agents_of(1).to_vec() {
        let (account, model, effort) = match agent.id {
            1 => (Some(2), "claude-opus-5-5", Some("medium")),
            2 => (Some(4), "gpt-5.6-terra", None),
            4 => (Some(4), "gpt-5.6-sol", Some("xhigh")),
            6 => (None, "gpt-5.6-terra", None), // started by agent 2, in its CLI
            _ => continue,
        };
        agent.account_id = account;
        agent.model = Some(model.into());
        agent.effort = effort.map(Into::into);
        m.apply(Event::AgentUpdated { agent });
    }
    m
}

/// `canvas-other-agent`: a chat that went from Claude to Codex and back.
pub fn other_agent() -> Model {
    let mut nodes = vec![
        you(1, None, "Make the timeout a setting."),
        agent(2, Some(1), "It is a setting now, 30 seconds by default."),
        you(3, Some(2), "Does an old settings file still load?"),
        agent(
            4,
            Some(3),
            "Yes. A file without the timeout gets the default.",
        ),
        you(5, Some(4), "Then write that into the README."),
        agent(6, Some(5), "Written, under Settings."),
    ];
    for n in &mut nodes[2..4] {
        n.account_id = 4;
    }
    nodes[3].content.replayed = Some(clerse_protocol::Replayed { left_out: 12 });
    let accounts = serde_json::json!(super::accounts());
    loaded(nodes, Call::AccountList {}, accounts)
}

/// A connected model of `nodes`, with `answer` to `call`; reply 2 selected.
pub(super) fn loaded(nodes: Vec<Node>, call: Call, answer: serde_json::Value) -> Model {
    let mut m = model_of(&nodes);
    laid_out(&mut m, Default::default());
    m.on_response(&call, Ok(answer));
    m.select(Some(2));
    m
}

pub fn scene(model: &Model) -> Scene {
    let ui = crate::derive::UiState {
        zoom_percent: 100,
        ..Default::default()
    };
    crate::derive::derive(model, &ui, crate::chat::live::unix_ms()).scene
}
