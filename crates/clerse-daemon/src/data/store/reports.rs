//! What agents in the background found and their chat has not been told (`features/reports.rs`). A row of
//! `settings` in the scope of the first message of the agent's own chat, so it goes with that chat.

use super::{DbResult, Store};
use clerse_protocol::{AgentId, NodeId};
use rusqlite::{Connection, params};
use serde::Deserialize;

const KEY: &str = "agent_report";

#[derive(Debug, Deserialize)]
pub struct OwedReport {
    pub agent: AgentId,
    /// The reply that started it: who goes on after that waits for the report.
    pub after: NodeId,
    /// The messages that took it along, one in each line of the chat.
    pub told: Vec<NodeId>,
}

/// Nothing for an agent that has not ended by itself.
pub(super) fn owe_on(db: &Connection, agent: AgentId) -> DbResult<()> {
    db.execute(
        "INSERT INTO settings (scope, key, value_json)
         SELECT 'node:' || child_node_id, ?2,
                json_object('agent', id, 'after', parent_node_id, 'told', json('[]'))
         FROM agents
         WHERE id = ?1 AND status IN ('done', 'failed') AND child_node_id IS NOT NULL
         ON CONFLICT (scope, key) DO UPDATE SET value_json = excluded.value_json",
        params![agent, KEY],
    )?;
    Ok(())
}

/// Message `by` is being stored and has the reports of `agents`, in the caller's transaction: they are
/// told with it or not at all.
pub(super) fn told_on(db: &Connection, agents: &[AgentId], by: NodeId) -> DbResult<()> {
    for agent in agents {
        db.execute(
            "UPDATE settings SET value_json = json_insert(value_json, '$.told[#]', ?3)
             WHERE key = ?2 AND scope = (SELECT 'node:' || child_node_id FROM agents WHERE id = ?1)",
            params![agent, KEY, by],
        )?;
    }
    Ok(())
}

impl Store {
    /// The chat of `agent`, which has ended, has yet to be told what it found. If that cannot be
    /// written, it is with the next save that works.
    pub fn owe_report(&self, agent: AgentId) {
        let db = self.db();
        let mut late = self.late();
        // While the row of the agent is older than its end, it does not say that it has one.
        if !late.agents.contains_key(&agent) {
            match owe_on(&db, agent) {
                Ok(()) => {
                    late.reports.remove(&agent);
                    return;
                }
                Err(e) => {
                    eprintln!("clerse-daemon: could not keep the report of agent {agent}: {e}")
                }
            }
        }
        late.reports.insert(agent);
    }

    pub fn owed_reports(&self) -> DbResult<Vec<OwedReport>> {
        self.save_late(&self.db());
        let rows = self.settings_named(KEY)?.into_iter();
        Ok(rows
            .filter_map(|(_, value)| serde_json::from_value(value).ok())
            .collect())
    }
}
