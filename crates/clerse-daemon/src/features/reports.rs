//! What agents in the background found, when their process could not tell the chat (ADR 0023): it ended
//! first, or its turn with the report had no right to run. The next message takes it along as a note.
//!
//! Kept as the setting [`KEY`] of the first message of the agent's own chat, so it goes with that chat.

use crate::App;
use crate::data::store::Step;
use crate::drivers::AnySession;
use crate::errors::internal;
use crate::features::agents::{TurnAgents, last_said};
use crate::features::shells::fenced;
use crate::features::spawned::cut;
use clerse_protocol::{Agent, AgentId, AgentStatus, NodeId, Role, RpcError};
use serde::{Deserialize, Serialize};
use serde_json::json;

const KEY: &str = "agent_report";

#[derive(Serialize, Deserialize)]
struct Owed {
    agent: AgentId,
    /// The reply that started it: who goes on after that waits for the report.
    after: NodeId,
    /// The messages that took it along, one in each line of the chat.
    told: Vec<NodeId>,
}

/// A report that a new message is about to take along.
pub(crate) struct Report {
    scope: String,
    owed: Owed,
    /// The note's name and text; `None`: the message is asked again, and brings the note it had.
    pub note: Option<(String, String)>,
}

/// `session` tells nothing any more: notes the reports of `agents`, its own, that are still due in it.
pub(crate) fn owe(app: &App, session: &AnySession, agents: &TurnAgents) {
    for task in session.untold() {
        let Some(id) = agents.named(&task) else {
            continue;
        };
        if let Err(e) = owe_one(app, id) {
            eprintln!(
                "clerse-daemon: the report of agent {id} will not be told: {}",
                e.message
            );
        }
    }
}

fn owe_one(app: &App, id: AgentId) -> Result<(), RpcError> {
    let Some(agent) = app.store.agent(id).map_err(internal)? else {
        return Ok(());
    };
    let ended = matches!(agent.status, AgentStatus::Done | AgentStatus::Failed);
    let (true, Some(chat)) = (ended, agent.child_node_id) else {
        return Ok(());
    };
    let owed = Owed {
        agent: id,
        after: agent.parent_node_id,
        told: vec![],
    };
    // Not while a message takes one along, which writes the same setting.
    let _order = app.clear_changes();
    (app.store
        .set_setting(&format!("node:{chat}"), KEY, &json!(owed)))
    .map_err(internal)
}

/// The reports for a message that goes on after `line`, since the last `/clear`, and in which nobody
/// has told them yet. `resent`: it asks that one again, with what that brought.
pub(crate) fn owed(
    app: &App,
    line: &[Step],
    resent: Option<NodeId>,
) -> Result<Vec<Report>, RpcError> {
    let mut reports = vec![];
    for (scope, value) in app.store.settings_named(KEY).map_err(internal)? {
        let Ok(owed) = serde_json::from_value::<Owed>(value) else {
            continue;
        };
        let has = |id: NodeId| line.iter().any(|s| s.id == id);
        if !has(owed.after) || owed.told.iter().any(|t| has(*t)) {
            continue;
        }
        let note = if resent.is_some_and(|r| owed.told.contains(&r)) {
            None
        } else {
            let Some(agent) = app.store.agent(owed.agent).map_err(internal)? else {
                continue;
            };
            Some(note(app, &agent)?)
        };
        reports.push(Report { scope, owed, note });
    }
    Ok(reports)
}

/// Message `by` has them.
pub(crate) fn told(app: &App, reports: Vec<Report>, by: NodeId) {
    for Report {
        scope, mut owed, ..
    } in reports
    {
        owed.told.push(by);
        if let Err(e) = app.store.set_setting(&scope, KEY, &json!(owed)) {
            let id = owed.agent;
            eprintln!("clerse-daemon: the report of agent {id} will be told once more: {e}");
        }
    }
}

/// The name and the text of the note that tells how `agent` ended.
fn note(app: &App, agent: &Agent) -> Result<(String, String), RpcError> {
    let nodes = app.store.agent_nodes(agent.id).map_err(internal)?;
    let reply = nodes.iter().rfind(|n| n.role == Role::Assistant);
    let content = reply.map(|n| &n.content);
    let end = match agent.status {
        AgentStatus::Failed => "failed",
        _ => "finished",
    };
    let why = match content.and_then(|c| c.error.as_deref()) {
        Some(why) => format!(": {why}"),
        None => String::new(),
    };
    let said = match content.and_then(last_said) {
        Some(said) => format!(
            "Its last message, which is its report:\n{}",
            fenced(&cut(said))
        ),
        None => "It said nothing.".to_owned(),
    };
    let name = &agent.description;
    let text = format!(
        "[Written by Clerse, not by the user: an agent you started in the background has ended, and \
         its process could not tell you. This is how it really ended, whatever else you were told of \
         it.]\n\nAgent: {name}\nResult: {end}{why}\n\n{said}"
    );
    Ok((format!("Agent \u{201c}{name}\u{201d} {end}"), text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use clerse_protocol::{NodeContent, NodeStatus};

    /// Each line of the chat that has the agent takes its report once: a branch too, and a message in
    /// the place of the one that had it. Not what comes before the agent.
    #[test]
    fn each_line_of_the_chat_takes_a_report_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let project = store.add_project("/tmp/reports", "demo").unwrap().id;
        let app = App::for_test(store);
        let node = |parent, role| {
            let content = NodeContent::default();
            let node = (app.store).insert_node(project, parent, role, NodeStatus::Done, content);
            node.unwrap().id
        };
        let root = node(None, Role::User);
        let starts = node(Some(root), Role::Assistant);
        let agents_task = node(None, Role::User);
        let agent = Agent {
            id: 0,
            project_id: project,
            chat_id: 0,
            parent_node_id: starts,
            parent_agent_id: None,
            tool_call_id: "t1".into(),
            child_node_id: Some(agents_task),
            description: "Job".into(),
            agent_type: None,
            model: None,
            account_id: None,
            effort: None,
            status: AgentStatus::Running,
            stuck: None,
            asks_folder: false,
            tool_call_count: 0,
            recent_tools: vec![],
            steps: vec![],
            answer: None,
            started_at: 1,
            ended_at: None,
        };
        let agent = app.store.save_agent(&agent, Some("a1")).unwrap();
        let at = |tip: NodeId, resent| {
            let line = app.store.context(tip).unwrap();
            owed(&app, &line, resent).unwrap()
        };
        owe_one(&app, agent.id).unwrap();
        assert!(at(starts, None).is_empty(), "it still works");

        let done = Agent {
            status: AgentStatus::Done,
            ..agent
        };
        let agent = app.store.save_agent(&done, Some("a1")).unwrap();
        owe_one(&app, agent.id).unwrap();
        assert!(at(root, None).is_empty());
        let reports = at(starts, None);
        assert!(reports[0].note.is_some());
        let message = node(Some(starts), Role::User);
        told(&app, reports, message);

        assert!(at(message, None).is_empty(), "this line has it");
        assert!(at(starts, None)[0].note.is_some(), "a branch has not");
        let again = at(starts, Some(message));
        assert!(again[0].note.is_none(), "asked again, it brings its note");
        let retry = node(Some(starts), Role::User);
        told(&app, again, retry);
        assert!(at(retry, None).is_empty());
    }
}
