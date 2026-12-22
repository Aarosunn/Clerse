//! Child chats: the agents replies started (table `agents`, ADR 0026).

use super::{DbResult, NODE_SELECT, Store, chat_of, enum_str, node_from_row, to_json};
use clerse_protocol::{AccountId, Agent, AgentId, AgentStatus, Node, NodeId, PlanTask};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `info_json`: what no query asks by.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Info {
    description: String,
    agent_type: Option<String>,
    model: Option<String>,
    account_id: Option<AccountId>,
    effort: Option<String>,
    stuck: Option<String>,
    tool_call_count: u32,
    recent_tools: Vec<String>,
    steps: Vec<PlanTask>,
    answer: Option<String>,
}

const COLUMNS: &str = "id, project_id, chat_id, parent_node_id, tool_call_id, child_node_id, \
                       status, info_json, started_at, ended_at, \
                       (SELECT n.agent_id FROM nodes n WHERE n.id = agents.parent_node_id)";

fn from_row(r: &Row) -> DbResult<Agent> {
    let status: String = r.get(6)?;
    let info: String = r.get(7)?;
    let info: Info = serde_json::from_str(&info).unwrap_or_default();
    Ok(Agent {
        id: r.get(0)?,
        project_id: r.get(1)?,
        chat_id: r.get(2)?,
        parent_node_id: r.get(3)?,
        parent_agent_id: r.get(10)?,
        tool_call_id: r.get(4)?,
        child_node_id: r.get(5)?,
        description: info.description,
        agent_type: info.agent_type,
        model: info.model,
        account_id: info.account_id,
        effort: info.effort,
        status: serde_json::from_value(Value::String(status)).unwrap_or(AgentStatus::Unknown),
        stuck: info.stuck,
        tool_call_count: info.tool_call_count,
        recent_tools: info.recent_tools,
        steps: info.steps,
        answer: info.answer,
        started_at: r.get(8)?,
        ended_at: r.get(9)?,
    })
}

fn info(a: &Agent) -> String {
    to_json(&Info {
        description: a.description.clone(),
        agent_type: a.agent_type.clone(),
        model: a.model.clone(),
        account_id: a.account_id,
        effort: a.effort.clone(),
        stuck: a.stuck.clone(),
        tool_call_count: a.tool_call_count,
        recent_tools: a.recent_tools.clone(),
        steps: a.steps.clone(),
        answer: a.answer.clone(),
    })
}

/// `now`, a change that could not be written, filed where the stored `row` of the same agent is.
fn filed(now: &Agent, row: &Agent) -> Agent {
    Agent {
        chat_id: row.chat_id,
        parent_node_id: row.parent_node_id,
        parent_agent_id: row.parent_agent_id,
        ..now.clone()
    }
}

/// Writes what changes of the stored agent `a`.
pub(super) fn write_late(db: &Connection, a: &Agent) -> DbResult<()> {
    db.execute(
        "UPDATE agents SET child_node_id = ?2, status = ?3, info_json = ?4, ended_at = ?5
         WHERE id = ?1",
        params![
            a.id,
            a.child_node_id,
            enum_str(&a.status),
            info(a),
            a.ended_at
        ],
    )?;
    Ok(())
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
    /// gives `id`, `chat_id` and `parent_agent_id`, the caller's are ignored: a new one is filed
    /// under the chat its reply is in now (`/clear` can make a branch a chat of its own while its
    /// turn runs), and [`Store::detach_branch_to_root`] moves it. `native_id`: what its CLI calls
    /// it. A change that cannot be written is kept in memory for the next save that works, like a
    /// node's.
    pub fn save_agent(&self, a: &Agent, native_id: Option<&str>) -> DbResult<Agent> {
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
        let saved = db.query_row(
            &sql,
            params![
                a.project_id,
                chat,
                a.parent_node_id,
                a.tool_call_id,
                a.child_node_id,
                native_id,
                enum_str(&a.status),
                info(a),
                a.started_at,
                a.ended_at
            ],
            from_row,
        );
        match saved {
            Ok(saved) => {
                self.late().agents.remove(&saved.id);
                self.save_late(&db);
                Ok(saved)
            }
            Err(e) if a.id != 0 => {
                eprintln!("clerse-daemon: could not save agent {}: {e}", a.id);
                self.late().agents.insert(a.id, a.clone());
                let row = format!("SELECT {COLUMNS} FROM agents WHERE id = ?1");
                Ok(filed(a, &db.query_row(&row, [a.id], from_row)?))
            }
            Err(e) => Err(e),
        }
    }

    /// Files agent `id` under another reply: the one that turned out to have started it.
    pub fn refile_agent(&self, id: AgentId, parent: NodeId) -> DbResult<()> {
        self.db().execute(
            "UPDATE agents SET parent_node_id = ?2 WHERE id = ?1",
            [id, parent],
        )?;
        Ok(())
    }

    /// The nodes of agent `id`'s own chat, unordered, without deleted branches.
    pub fn agent_nodes(&self, id: AgentId) -> DbResult<Vec<Node>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "WITH RECURSIVE gone(id) AS (
                 SELECT id FROM nodes WHERE agent_id = ?1 AND deleted_at IS NOT NULL
                 UNION SELECT n.id FROM nodes n JOIN gone g ON n.parent_id = g.id)
             {NODE_SELECT} WHERE agent_id = ?1 AND id NOT IN gone"
        ))?;
        stmt.query_map([id], node_from_row)?
            .map(|n| n.map(|n| self.overlay(n)))
            .collect()
    }

    /// The chat `node` is in, for `agent.list`: an agent's own chat is part of the one it was
    /// started in.
    pub fn agents_chat(&self, node: NodeId) -> DbResult<NodeId> {
        chat_of(&self.db(), node)
    }

    /// Every agent of the chat `chat_id`, oldest first.
    pub fn agents(&self, chat_id: NodeId) -> DbResult<Vec<Agent>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "SELECT {COLUMNS} FROM agents WHERE chat_id = ?1 ORDER BY id"
        ))?;
        let late = self.late();
        stmt.query_map([chat_id], from_row)?
            .map(|a| {
                a.map(|a| match late.agents.get(&a.id) {
                    Some(now) => filed(now, &a),
                    None => a,
                })
            })
            .collect()
    }

    /// Ends the agents that still run, of the reply `node` (and those they started) or, at start-up
    /// (their processes died with the last daemon), of all; returns them.
    pub fn end_agents(
        &self,
        node: Option<NodeId>,
        status: AgentStatus,
        now: i64,
    ) -> DbResult<Vec<Agent>> {
        // One condition each: with an OR in it, every turn's end would read all agents ever started.
        let (started, whose) = match node {
            Some(_) => (
                "WITH RECURSIVE mine(id) AS (
                     SELECT ?1 UNION
                     SELECT n.id FROM mine JOIN agents a ON a.parent_node_id = mine.id
                                           JOIN nodes n ON n.agent_id = a.id)",
                "parent_node_id IN mine",
            ),
            None => ("", "?1 IS NULL"),
        };
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "{started} UPDATE agents SET status = ?2, ended_at = MAX(?3, started_at)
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
            parent_agent_id: None,
            tool_call_id: call.into(),
            child_node_id: None,
            description: String::new(),
            agent_type: None,
            model: None,
            account_id: None,
            effort: None,
            status: AgentStatus::Running,
            stuck: Some("no answer".into()),
            tool_call_count: 0,
            recent_tools: vec![],
            steps: vec![],
            answer: None,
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
        let a = Agent {
            account_id: Some(2),
            effort: Some("low".into()),
            ..agent(chat, parent, "t1")
        };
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

    /// However deep it is, an agent of an agent is found, paid, ended and purged with the reply
    /// that started the first one.
    #[test]
    fn an_agent_of_an_agent_belongs_to_the_outer_chat() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("clerse.db")).unwrap();
        let p = s.add_project("/tmp/nested", "demo").unwrap().id;
        let first = reply(&s, p, None, NodeContent::default());
        let head = reply(&s, p, Some(first), NodeContent::default());
        let (chat, branch) = (
            root(&s, first),
            s.get_node(head).unwrap().unwrap().parent_id,
        );
        let mut under = head;
        let mut made: Vec<i64> = vec![];
        for call in ["outer", "middle", "inner"] {
            let a = s.save_agent(&agent(0, under, call), None).unwrap();
            assert_eq!((a.chat_id, a.parent_agent_id), (chat, made.last().copied()));
            let own = NodeContent {
                agent_id: Some(a.id),
                cost_usd: Some(1.0),
                ..Default::default()
            };
            under = reply(&s, p, None, own);
            assert_eq!(s.agent_nodes(a.id).unwrap().len(), 2);
            made.push(a.id);
        }
        let other = s.save_agent(&agent(0, first, "other"), None).unwrap().id;

        let report = s.cost_report(1, 0, crate::data::store::now_ms()).unwrap();
        let by_chat: Vec<_> = (report.by_chat.iter())
            .map(|c| (c.root_node, c.usd))
            .collect();
        assert_eq!(by_chat, [(chat, 3.0)]);

        s.detach_branch_to_root(branch.unwrap(), chat).unwrap();
        let starters: Vec<_> = (s.agents(branch.unwrap()).unwrap().iter())
            .map(|a| a.parent_agent_id)
            .collect();
        assert_eq!(starters, [None, Some(made[0]), Some(made[1])]);
        let ids = |list: Vec<Agent>| list.iter().map(|a| a.id).collect::<Vec<_>>();
        assert_eq!(ids(s.agents(branch.unwrap()).unwrap()), made);
        assert_eq!(ids(s.agents(chat).unwrap()), [other]);

        let mut ended = ids(s.end_agents(Some(head), AgentStatus::Done, 5).unwrap());
        ended.sort_unstable();
        assert_eq!(ended, made);

        s.soft_delete_node(branch.unwrap()).unwrap();
        s.purge_deleted(i64::MAX).unwrap();
        assert!(s.get_node(under).unwrap().is_none());
        assert_eq!(ids(s.agents(chat).unwrap()), [other]);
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
