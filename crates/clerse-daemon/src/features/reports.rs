//! What agents in the background found, when their process could not tell the chat (ADR 0023): it ended
//! first, or its turn with the report had no right to run. The next message takes it along as a note.
//!
//! What is owed, and which messages told it: `data/store/reports.rs`.

use crate::App;
use crate::data::store::Step;
use crate::drivers::AnySession;
use crate::errors::internal;
use crate::features::agents::{TurnAgents, last_said};
use crate::features::shells::fenced;
use crate::features::spawned::cut;
use clerse_protocol::{Agent, AgentId, AgentStatus, NodeId, Role, RpcError};

/// A report that a new message is about to take along.
pub(crate) struct Report {
    pub agent: AgentId,
    /// The note's name and text; `None`: the message is asked again, and brings the note it had.
    pub note: Option<(String, String)>,
}

/// `session` tells nothing any more: notes the reports of `agents`, its own, that are still due in it.
pub(crate) fn owe(app: &App, session: &AnySession, agents: &TurnAgents) {
    for task in session.untold() {
        if let Some(id) = agents.named(&task) {
            app.store.owe_report(id);
        }
    }
}

/// The reports for a message that goes on after `line`, since the last `/clear`, and in which nobody
/// has told them yet. `resent`: it asks that one again, with what that brought.
pub(crate) fn owed(
    app: &App,
    line: &[Step],
    resent: Option<NodeId>,
) -> Result<Vec<Report>, RpcError> {
    let mut reports = vec![];
    for owed in app.store.owed_reports().map_err(internal)? {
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
        let agent = owed.agent;
        reports.push(Report { agent, note });
    }
    Ok(reports)
}

/// Beside the note stands what Claude's CLI writes when it opens a session again whose agent was
/// still at work: status `failed`, `Background agent "…" didn't finish before the previous session
/// ended`. Claude believes that one unless it is named.
const FALSE_NOTICE: &str = "The notice that it \"didn't finish before the previous session ended\" \
     (status \"failed\") is wrong for this agent: it did finish. What it changed and what it reported \
     stand.\n\n";

/// The name and the text of the note that tells how `agent` ended.
fn note(app: &App, agent: &Agent) -> Result<(String, String), RpcError> {
    let nodes = app.store.agent_nodes(agent.id).map_err(internal)?;
    let reply = nodes.iter().rfind(|n| n.role == Role::Assistant);
    let content = reply.map(|n| &n.content);
    let (end, notice) = match agent.status {
        AgentStatus::Done => ("finished", FALSE_NOTICE),
        AgentStatus::Failed => ("failed", ""),
        AgentStatus::Stopped => ("stopped", ""),
        AgentStatus::Running | AgentStatus::Unknown => ("ended", ""),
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
         it.]\n\nAgent: {name}\nResult: {end}{why}\n\n{notice}{said}"
    );
    Ok((format!("Agent \u{201c}{name}\u{201d} {end}"), text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::{Along, Store};
    use clerse_protocol::{NodeContent, NodeStatus};

    fn agent_of(project_id: i64, reply: NodeId, task: NodeId) -> Agent {
        Agent {
            id: 0,
            project_id,
            chat_id: 0,
            parent_node_id: reply,
            parent_agent_id: None,
            tool_call_id: "t1".into(),
            child_node_id: Some(task),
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
        }
    }

    #[test]
    fn only_a_finished_agent_is_said_to_have_finished() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let project = store.add_project("/tmp/reports", "demo").unwrap().id;
        let app = App::for_test(store);
        let node = |parent, role, content| {
            let node = (app.store).insert_node(project, parent, role, NodeStatus::Done, content);
            node.unwrap().id
        };
        let root = node(None, Role::User, NodeContent::default());
        let starts = node(Some(root), Role::Assistant, NodeContent::default());
        let task = node(None, Role::User, NodeContent::default());
        let agent = agent_of(project, starts, task);
        let agent = app.store.save_agent(&agent, Some("a1")).unwrap();
        let reply = NodeContent {
            text: "The file is made.".into(),
            agent_id: Some(agent.id),
            ..Default::default()
        };
        node(Some(task), Role::Assistant, reply);
        let note = |status| {
            note(
                &app,
                &Agent {
                    status,
                    ..agent.clone()
                },
            )
            .unwrap()
        };
        let (name, text) = note(AgentStatus::Done);
        assert_eq!(name, "Agent \u{201c}Job\u{201d} finished");
        let told = "Result: finished\n\nThe notice that it \"didn't finish before the previous session \
                    ended\" (status \"failed\") is wrong for this agent: it did finish. What it \
                    changed and what it reported stand.\n\nIts last message, which is its report:\n";
        assert!(
            text.contains(told) && text.contains("The file is made."),
            "{text}"
        );
        for (status, word) in [
            (AgentStatus::Failed, "failed"),
            (AgentStatus::Stopped, "stopped"),
            (AgentStatus::Unknown, "ended"),
        ] {
            let (name, text) = note(status);
            assert_eq!(name, format!("Agent \u{201c}Job\u{201d} {word}"));
            let told = format!("Result: {word}\n\nIts last message");
            assert!(text.contains(&told), "{text}");
        }
    }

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
        let message = |parent, reports: &[AgentId]| {
            let along = Along {
                starts: None,
                reports,
            };
            let none = NodeContent::default;
            (app.store).insert_turn(1, project, Some(parent), none(), none(), along)
        };
        let root = node(None, Role::User);
        let starts = node(Some(root), Role::Assistant);
        let agents_task = node(None, Role::User);
        let agent = agent_of(project, starts, agents_task);
        let agent = app.store.save_agent(&agent, Some("a1")).unwrap();
        let at = |tip: NodeId, resent| {
            let line = app.store.context(tip).unwrap();
            owed(&app, &line, resent).unwrap()
        };
        app.store.owe_report(agent.id);
        assert!(at(starts, None).is_empty(), "it still works");

        let done = Agent {
            status: AgentStatus::Done,
            ..agent
        };
        // Neither the agent's end nor that its report is owed can be written at first.
        app.store.hide_table("settings", true);
        app.store.hide_table("agents", true);
        let _ = app.store.save_agent(&done, Some("a1"));
        app.store.owe_report(agent.id);
        app.store.hide_table("agents", false);
        assert!(app.store.owed_reports().is_err());
        app.store.hide_table("settings", false);
        assert!(at(root, None).is_empty());
        let reports = at(starts, None);
        assert!(reports[0].note.is_some());
        // The message is told with the mark that it has the report, or it is not stored.
        let stored = app.store.list_visible_nodes(project).unwrap().len();
        app.store.hide_table("settings", true);
        assert!(message(starts, &[agent.id]).is_err());
        app.store.hide_table("settings", false);
        let now = app.store.list_visible_nodes(project).unwrap().len();
        assert_eq!(now, stored);
        let first = message(starts, &[agent.id]).unwrap().0.id;

        assert!(at(first, None).is_empty(), "this line has it");
        assert!(at(starts, None)[0].note.is_some(), "a branch has not");
        let again = at(starts, Some(first));
        assert!(again[0].note.is_none(), "asked again, it brings its note");
        let retry = message(starts, &[agent.id]).unwrap().0.id;
        assert!(at(retry, None).is_empty());
    }
}
