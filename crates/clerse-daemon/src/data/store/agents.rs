//! Child chats: the agents replies started (table `agents`, ADR 0026).

use super::{DbResult, Store, chat_of, enum_str, to_json};
use clerse_protocol::{Agent, AgentId, AgentStatus, NodeId, PlanTask};
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `info_json`: what no query asks by.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Info {
    description: String,
    agent_type: Option<String>,
    model: Option<String>,
    stuck: Option<String>,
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
        stuck: info.stuck,
        tool_call_count: info.tool_call_count,
        recent_tools: info.recent_tools,
        steps: info.steps,
        started_at: r.get(8)?,
        ended_at: r.get(9)?,
    })
}

impl Store {
    /// The reply that started agent `id`.
    pub fn agent_parent(&self, id: AgentId) -> DbResult<Option<NodeId>> {
        self.db()
            .query_row(
                "SELECT parent_node_id FROM agents WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
    }

    /// Stores `a` as it is now, by the tool call that started it, and returns the record. The store
    /// gives `id` and `chat_id`, the caller's are ignored: a new one is filed under the chat its
    /// reply is in now (`/clear` can make a branch a chat of its own while its turn runs), and
    /// [`Store::detach_branch_to_root`] moves it. `native_id`: what its CLI calls it.
    pub fn save_agent(&self, a: &Agent, native_id: Option<&str>) -> DbResult<Agent> {
        let info = to_json(&Info {
            description: a.description.clone(),
            agent_type: a.agent_type.clone(),
            model: a.model.clone(),
            stuck: a.stuck.clone(),
            tool_call_count: a.tool_call_count,
            recent_tools: a.recent_tools.clone(),
            steps: a.steps.clone(),
        });
        let db = self.db();
        let sql = format!(
            "INSERT INTO agents (project_id, chat_id, parent_node_id, tool_call_id, child_node_id,
                                 native_id, status, info_json, started_at, ended_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (parent_node_id, tool_call_id) DO UPDATE SET
                 child_node_id = excluded.child_node_id, native_id = excluded.native_id,
                 status = excluded.status, info_json = excluded.info_json,
                 ended_at = excluded.ended_at
             RETURNING {COLUMNS}"
        );
        // Stored ones keep theirs: only a new one asks for the walk up to its chat.
        let chat = match a.id {
            0 => chat_of(&db, a.parent_node_id)?,
            _ => a.chat_id,
        };
        db.query_row(
            &sql,
            params![
                a.project_id,
                chat,
                a.parent_node_id,
                a.tool_call_id,
                a.child_node_id,
                native_id,
                enum_str(&a.status),
                info,
                a.started_at,
                a.ended_at
            ],
            from_row,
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
        // One condition each: with an OR in it, every turn's end would read all agents ever started.
        let whose = match node {
            Some(_) => "parent_node_id = ?1",
            None => "?1 IS NULL",
        };
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "UPDATE agents SET status = ?2, ended_at = MAX(?3, started_at)
             WHERE {whose} AND status = 'running' RETURNING {COLUMNS}"
        ))?;
        stmt.query_map(params![node, enum_str(&status), now], from_row)?
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{NodeContent, NodeStatus, ProjectId, Role};

    fn reply(s: &Store, p: ProjectId, parent: Option<NodeId>, content: NodeContent) -> NodeId {
        let ask = NodeContent {
            agent_id: content.agent_id,
            ..Default::default()
        };
        let user = (s.insert_node(p, parent, Role::User, NodeStatus::Done, ask)).unwrap();
        let role = Role::Assistant;
        (s.insert_node(p, Some(user.id), role, NodeStatus::Done, content))
            .unwrap()
            .id
    }

    fn agent(chat_id: NodeId, parent_node_id: NodeId, call: &str) -> Agent {
        Agent {
            id: 0,
            project_id: 1,
            chat_id,
            parent_node_id,
            tool_call_id: call.into(),
            child_node_id: None,
            description: String::new(),
            agent_type: None,
            model: None,
            status: AgentStatus::Running,
            stuck: Some("no answer".into()),
            tool_call_count: 0,
            recent_tools: vec![],
            steps: vec![],
            started_at: 1,
            ended_at: None,
        }
    }

    fn root(s: &Store, reply: NodeId) -> NodeId {
        s.ancestors(reply).unwrap()[0].id
    }

    /// An agent's own chat is stored like any other, but it is no chat of the project: not in the
    /// list, its money counts to the chat that started it, and it goes when that one is purged.
    #[test]
    fn an_agents_own_chat_belongs_to_the_reply_that_started_it() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("clerse.db")).unwrap();
        let p = s.add_project("/tmp/child", "demo").unwrap().id;
        let cost = |usd| NodeContent {
            cost_usd: Some(usd),
            ..Default::default()
        };
        let parent = reply(&s, p, None, cost(1.0));
        let chat = root(&s, parent);
        let a = agent(chat, parent, "t1");
        let id = s.save_agent(&a, Some("thread-1")).unwrap().id;
        let own = |usd| NodeContent {
            cost_usd: usd,
            agent_id: Some(id),
            ..Default::default()
        };
        let child = reply(&s, p, None, own(Some(0.5)));
        // A message sent in it belongs to the agent too, marked by the caller or not.
        let next = reply(&s, p, Some(child), NodeContent::default());
        assert_eq!(
            s.get_node(next).unwrap().unwrap().content.agent_id,
            Some(id)
        );

        assert_eq!(
            s.get_node(child).unwrap().unwrap().content.agent_id,
            Some(id)
        );
        let listed: Vec<_> = (s.list_visible_nodes(p).unwrap().iter())
            .map(|n| n.id)
            .collect();
        assert_eq!(listed, [chat, parent]);
        let report = s.cost_report(1, 0, crate::data::store::now_ms()).unwrap();
        let by_chat: Vec<_> = report
            .by_chat
            .iter()
            .map(|c| (c.root_node, c.usd))
            .collect();
        assert_eq!(by_chat, [(chat, 1.5)]);
        assert_eq!(report.turns_without_cost, 0);

        let linked = Agent {
            child_node_id: Some(root(&s, child)),
            ..a
        };
        assert_eq!(s.save_agent(&linked, None).unwrap().id, id);
        assert_eq!(s.agents(chat).unwrap(), [Agent { id, ..linked }]);
        s.soft_delete_node(chat).unwrap();
        s.purge_deleted(i64::MAX).unwrap();
        assert!(s.get_node(child).unwrap().is_none());
        assert!(s.agents(chat).unwrap().is_empty());
    }

    /// `/clear` makes a branch a chat of its own; `agent.list` asks by chat.
    #[test]
    fn a_branch_that_becomes_a_chat_takes_its_agents() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("clerse.db")).unwrap();
        let p = s.add_project("/tmp/detach", "demo").unwrap().id;
        let first = reply(&s, p, None, NodeContent::default());
        let chat = root(&s, first);
        let branch = reply(&s, p, Some(first), NodeContent::default());
        let head = s.get_node(branch).unwrap().unwrap().parent_id.unwrap();
        // One made at the first message of the chat, which has nothing above it, and one made at
        // that one's first message.
        let beside = |message| {
            let made = NodeContent {
                branch_head: true,
                branch_of: Some(message),
                ..Default::default()
            };
            (s.insert_node(p, None, Role::User, NodeStatus::Done, made))
                .unwrap()
                .id
        };
        let at_first = beside(chat);
        let nested = beside(at_first);
        s.save_agent(&agent(0, first, "stays"), None).unwrap();
        s.save_agent(&agent(0, branch, "goes"), None).unwrap();
        s.save_agent(
            &agent(
                0,
                reply(&s, p, Some(nested), NodeContent::default()),
                "nested",
            ),
            None,
        )
        .unwrap();

        s.detach_branch_to_root(head, chat).unwrap();
        let calls = |chat| -> Vec<_> {
            (s.agents(chat).unwrap().into_iter())
                .map(|a| a.tool_call_id)
                .collect()
        };
        assert_eq!(
            (calls(chat), calls(head)),
            (
                vec!["stays".to_owned(), "nested".to_owned()],
                vec!["goes".to_owned()]
            )
        );
        s.detach_branch_to_root(at_first, chat).unwrap();
        assert_eq!(calls(chat), ["stays"]);
        assert_eq!(calls(at_first), ["nested"]);
    }
}
