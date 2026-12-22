//! Child chats: the agents replies started (table `agents`, ADR 0026).

use super::{DbResult, Store, enum_str, to_json};
use clerse_protocol::{Agent, AgentId, AgentStatus, NodeId, PlanTask};
use rusqlite::{Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `info_json`: what no query asks by.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Info {
    description: String,
    agent_type: Option<String>,
    model: Option<String>,
    tool_call_count: u32,
    recent_tools: Vec<String>,
    steps: Vec<PlanTask>,
}

const COLUMNS: &str = "id, project_id, chat_id, parent_node_id, tool_call_id, child_node_id, \
                       status, info_json, started_at, ended_at";

fn from_row(r: &Row) -> DbResult<Agent> {
    let status: String = r.get(6)?;
    let info: String = r.get(7)?;
    let info: Info = serde_json::from_str(&info).unwrap_or_default();
    Ok(Agent {
        id: r.get(0)?,
        project_id: r.get(1)?,
        chat_id: r.get(2)?,
        parent_node_id: r.get(3)?,
        tool_call_id: r.get(4)?,
        child_node_id: r.get(5)?,
        description: info.description,
        agent_type: info.agent_type,
        model: info.model,
        status: serde_json::from_value(Value::String(status)).unwrap_or(AgentStatus::Unknown),
        tool_call_count: info.tool_call_count,
        recent_tools: info.recent_tools,
        steps: info.steps,
        started_at: r.get(8)?,
        ended_at: r.get(9)?,
    })
}

impl Store {
    /// Stores `a` as it is now, by the tool call that started it (its `id` is ignored); returns
    /// its id. `native_id`: what its CLI calls it.
    pub fn save_agent(&self, a: &Agent, native_id: Option<&str>) -> DbResult<AgentId> {
        let info = to_json(&Info {
            description: a.description.clone(),
            agent_type: a.agent_type.clone(),
            model: a.model.clone(),
            tool_call_count: a.tool_call_count,
            recent_tools: a.recent_tools.clone(),
            steps: a.steps.clone(),
        });
        self.db().query_row(
            "INSERT INTO agents (project_id, chat_id, parent_node_id, tool_call_id, child_node_id,
                                 native_id, status, info_json, started_at, ended_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (parent_node_id, tool_call_id) DO UPDATE SET
                 child_node_id = excluded.child_node_id, native_id = excluded.native_id,
                 status = excluded.status, info_json = excluded.info_json,
                 ended_at = excluded.ended_at
             RETURNING id",
            params![
                a.project_id,
                a.chat_id,
                a.parent_node_id,
                a.tool_call_id,
                a.child_node_id,
                native_id,
                enum_str(&a.status),
                info,
                a.started_at,
                a.ended_at
            ],
            |r| r.get(0),
        )
    }

    /// Every agent of the chat `chat_id`, oldest first.
    pub fn agents(&self, chat_id: NodeId) -> DbResult<Vec<Agent>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "SELECT {COLUMNS} FROM agents WHERE chat_id = ?1 ORDER BY id"
        ))?;
        stmt.query_map([chat_id], from_row)?.collect()
    }

    /// Ends the agents that still run, of the reply `node` or (at start-up: their processes died
    /// with the last daemon) of all; returns them.
    pub fn end_agents(
        &self,
        node: Option<NodeId>,
        status: AgentStatus,
        now: i64,
    ) -> DbResult<Vec<Agent>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "UPDATE agents SET status = ?2, ended_at = MAX(?3, started_at)
             WHERE status = 'running' AND (?1 IS NULL OR parent_node_id = ?1)
             RETURNING {COLUMNS}"
        ))?;
        stmt.query_map(params![node, enum_str(&status), now], from_row)?
            .collect()
    }
}
