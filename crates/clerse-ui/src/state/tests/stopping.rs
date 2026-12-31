use super::*;
use clerse_protocol::{Agent, AgentStatus, Shell, ShellStatus};

const AGENTS: Call = Call::AgentList { node_id: 1 };
const SHELLS: Call = Call::ShellList { node_id: 1 };

fn agent(id: i64, status: AgentStatus) -> Agent {
    serde_json::from_value(json!({"id": id, "project_id": 1, "chat_id": 1,
        "parent_node_id": 2, "tool_call_id": format!("t{id}"), "child_node_id": id * 10,
        "description": "two", "account_id": 1, "status": status, "started_at": id}))
    .unwrap()
}

fn shell(id: i64, chat: NodeId, status: ShellStatus) -> Shell {
    serde_json::from_value(json!({"id": id, "project_id": chat, "chat_id": chat,
        "parent_node_id": 2, "tool_call_id": format!("t{id}"), "command": "npm run dev",
        "status": status, "started_at": id}))
    .unwrap()
}

fn stopping_an_agent() -> Model {
    let mut m = model();
    let runs = [7, 8].map(|id| agent(id, AgentStatus::Running));
    m.on_response(&AGENTS, Ok(json!(runs)));
    let stop = Call::TurnCancel { node_id: Some(80) };
    assert_eq!(m.stop_agent(8), [stop]);
    assert_eq!(m.status, "stopping two");
    m
}

fn stopping_a_shell(list: &Call, chat: NodeId) -> Model {
    let mut m = model();
    let runs = [7, 8].map(|id| shell(id, chat, ShellStatus::Running));
    m.on_response(list, Ok(json!(runs)));
    assert_eq!(m.stop_shell(8), [Call::ShellStop { shell_id: 8 }]);
    assert_eq!(m.status, "stopping npm run dev");
    m
}

#[test]
fn stopping_an_agent_is_said_until_that_agent_has_ended() {
    let mut m = stopping_an_agent();
    let mut say = |agent| {
        m.apply(Event::AgentUpdated { agent });
        m.status.clone()
    };
    let works_on = Agent {
        tool_call_count: 3,
        ..agent(8, AgentStatus::Running)
    };
    assert_eq!(say(works_on), "stopping two");
    let its_namesake = agent(7, AgentStatus::Done);
    assert_eq!(say(its_namesake), "stopping two", "another one ended");
    assert_eq!(say(agent(8, AgentStatus::Stopped)), "");

    let mut m = stopping_an_agent();
    m.status = "message copied".into();
    let agent = agent(8, AgentStatus::Stopped);
    m.apply(Event::AgentUpdated { agent });
    assert_eq!(m.status, "message copied", "a newer line stays");
}

#[test]
fn an_agent_that_ended_unheard_is_no_longer_said_to_be_stopping() {
    let mut m = stopping_an_agent();
    let list = |of_8| json!([agent(7, AgentStatus::Running), agent(8, of_8)]);
    m.on_response(&AGENTS, Ok(list(AgentStatus::Running)));
    assert_eq!(m.status, "stopping two");
    m.on_response(&AGENTS, Ok(list(AgentStatus::Stopped)));
    assert_eq!(m.status, "");
}

#[test]
fn stopping_a_command_is_said_until_that_command_has_ended() {
    let mut m = stopping_a_shell(&SHELLS, 1);
    let mut say = |shell| {
        m.apply(Event::ShellUpdated { shell });
        m.status.clone()
    };
    let its_twin = shell(7, 1, ShellStatus::Done);
    assert_eq!(say(its_twin), "stopping npm run dev", "another one ended");
    assert_eq!(say(shell(8, 1, ShellStatus::Stopped)), "");
}

#[test]
fn a_command_that_ended_unheard_is_no_longer_said_to_be_stopping() {
    let mut m = stopping_a_shell(&SHELLS, 1);
    let list = |of_8| json!([shell(7, 1, ShellStatus::Running), shell(8, 1, of_8)]);
    m.on_response(&SHELLS, Ok(list(ShellStatus::Running)));
    assert_eq!(m.status, "stopping npm run dev");
    m.on_response(&SHELLS, Ok(list(ShellStatus::Stopped)));
    assert_eq!(m.status, "");
}

#[test]
fn a_command_of_another_canvas_is_said_to_be_stopping_until_the_answer() {
    let running = Call::ShellRunning {};
    let mut m = stopping_a_shell(&running, 70);
    let stop = |shell_id| Call::ShellStop { shell_id };
    m.on_response(&stop(7), Ok(json!(null)));
    assert_eq!(m.status, "stopping npm run dev", "another one ended");
    m.on_response(&stop(8), Ok(json!(null)));
    assert_eq!(m.status, "");
}
