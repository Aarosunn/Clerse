use super::messages::add_message_on;
use super::settings::set_setting_on;
use super::{
    DbResult, NODE_SELECT, NewMessage, Store, chat_of, enum_str, insert_node_on, node_from_row,
    repos, to_json,
};
use clerse_protocol::{
    AccountId, Agent, AgentId, AgentStatus, FolderAsked, Node, NodeContent, NodeId, NodeStatus,
    PlanTask, Role,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Info {
    description: String,
    agent_type: Option<String>,
    model: Option<String>,
    account_id: Option<AccountId>,
    effort: Option<String>,
    stuck: Option<String>,
    asks_folder: bool,
    asks_about: Option<FolderAsked>,
    tool_call_count: u32,
    recent_tools: Vec<String>,
    steps: Vec<PlanTask>,
    answer: Option<String>,
}

const COLUMNS: &str = "id, project_id, chat_id, parent_node_id, tool_call_id, child_node_id, \
                       status, info_json, started_at, ended_at, \
                       (SELECT n.agent_id FROM nodes n WHERE n.id = agents.parent_node_id), \
                       (SELECT MIN(r.id) FROM nodes r WHERE r.parent_id = agents.child_node_id)";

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
        reply_node_id: r.get(11)?,
        description: info.description,
        agent_type: info.agent_type,
        model: info.model,
        account_id: info.account_id,
        effort: info.effort,
        status: serde_json::from_value(Value::String(status)).unwrap_or(AgentStatus::Unknown),
        stuck: info.stuck,
        asks_folder: info.asks_folder,
        asks_about: info.asks_about,
        tool_call_count: info.tool_call_count,
        recent_tools: info.recent_tools,
        steps: info.steps,
        answer: info.answer,
        started_at: r.get(8)?,
        ended_at: r.get(9)?,
        quiet_since: None,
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
        asks_folder: a.asks_folder,
        asks_about: a.asks_about.clone(),
        tool_call_count: a.tool_call_count,
        recent_tools: a.recent_tools.clone(),
        steps: a.steps.clone(),
        answer: a.answer.clone(),
    })
}

fn filed(now: &Agent, row: &Agent) -> Agent {
    Agent {
        chat_id: row.chat_id,
        parent_node_id: row.parent_node_id,
        parent_agent_id: row.parent_agent_id,
        reply_node_id: row.reply_node_id,
        ..now.clone()
    }
}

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

fn save_agent_on(db: &Connection, a: &Agent, native_id: Option<&str>) -> DbResult<Agent> {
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
    let chat = match a.id {
        0 => chat_of(db, a.parent_node_id)?,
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
            info(a),
            a.started_at,
            a.ended_at
        ],
        from_row,
    )
}

fn end_helper_on(db: &mut Connection, helper: &Agent, note: &NewMessage) -> DbResult<Agent> {
    let tx = db.transaction()?;
    let saved = save_agent_on(&tx, helper, None)?;
    add_message_on(&tx, note)?;
    tx.commit()?;
    Ok(saved)
}

const GIVEN_TO: &str = "given_to";

const IN_ITS_CLI: &str = "json_extract(info_json, '$.account_id') IS NULL";

impl Store {
    pub(crate) fn agents_that_wait(&self) -> DbResult<Vec<Agent>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "SELECT {COLUMNS} FROM agents
             WHERE status = 'running' AND json_extract(info_json, '$.asks_folder') ORDER BY id"
        ))?;
        let late = self.late();
        let mut waits: Vec<Agent> = stmt
            .query_map([], from_row)?
            .map(|a| {
                a.map(|a| {
                    late.agents
                        .get(&a.id)
                        .map_or(a.clone(), |now| filed(now, &a))
                })
            })
            .collect::<DbResult<_>>()?;
        waits.retain(|a| a.status == AgentStatus::Running && a.asks_folder);
        Ok(waits)
    }

    pub(crate) fn agent_parent(&self, id: AgentId) -> DbResult<Option<NodeId>> {
        self.db()
            .query_row(
                "SELECT parent_node_id FROM agents WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
    }

    pub(crate) fn save_agent(&self, a: &Agent, native_id: Option<&str>) -> DbResult<Agent> {
        let db = self.db();
        let stored = || {
            let row = format!("SELECT {COLUMNS} FROM agents WHERE id = ?1");
            db.query_row(&row, [a.id], from_row)
        };
        if self.is_erased_node(a.parent_node_id) {
            return stored();
        }
        let saved = save_agent_on(&db, a, native_id);
        match saved {
            Ok(saved) => {
                self.late().agents.remove(&saved.id);
                self.save_late(&db);
                Ok(saved)
            }
            Err(e) if a.id != 0 => {
                eprintln!("clerse-daemon: could not save agent {}: {e}", a.id);
                self.late().agents.insert(a.id, a.clone());
                Ok(stored().map_or_else(|_| a.clone(), |row| filed(a, &row)))
            }
            Err(e) => Err(e),
        }
    }

    pub(crate) fn end_helper(&self, helper: &Agent, note: &NewMessage) -> DbResult<Agent> {
        let mut db = self.db();
        if !self.is_erased_node(helper.parent_node_id) {
            match end_helper_on(&mut db, helper, note) {
                Ok(saved) => {
                    self.late().agents.remove(&saved.id);
                    self.save_late(&db);
                    self.to_disk.notify_one();
                    return Ok(saved);
                }
                Err(e) => eprintln!(
                    "clerse-daemon: chat {} is not told that agent {} ended: {e}",
                    note.head, helper.id
                ),
            }
        }
        drop(db);
        self.save_agent(helper, None)
    }

    pub(crate) fn insert_agent(
        &self,
        a: &Agent,
        mut task: NodeContent,
        reply: NodeContent,
    ) -> DbResult<(Agent, Node, Node)> {
        let mut db = self.db();
        let tx = db.transaction()?;
        task.repos = repos::asked_with(&tx, a.parent_node_id)?;
        let mut agent = save_agent_on(&tx, a, None)?;
        let node = |parent, role, status, content| {
            let content = NodeContent {
                agent_id: Some(agent.id),
                ..content
            };
            let (account, project) = (a.account_id, a.project_id);
            insert_node_on(&tx, account, project, parent, role, status, content)
        };
        let task = node(None, Role::User, NodeStatus::Done, task)?;
        let reply = node(Some(task.id), Role::Assistant, NodeStatus::Streaming, reply)?;
        agent.child_node_id = Some(task.id);
        let agent = save_agent_on(&tx, &agent, None)?;
        let no_one = Value::Array(vec![]);
        set_setting_on(&tx, &format!("node:{}", reply.id), GIVEN_TO, &no_one)?;
        tx.commit()?;
        self.to_disk.notify_one();
        Ok((agent, task, reply))
    }

    pub(crate) fn agent(&self, id: AgentId) -> DbResult<Option<Agent>> {
        let db = self.db();
        let sql = format!("SELECT {COLUMNS} FROM agents WHERE id = ?1");
        let stored = db.query_row(&sql, [id], from_row).optional()?;
        let late = self.late();
        Ok(stored.map(|a| match late.agents.get(&id) {
            Some(now) => filed(now, &a),
            None => a,
        }))
    }

    pub(crate) fn given_to(&self, helper: &Agent) -> DbResult<Option<Vec<NodeId>>> {
        let Some(reply) = helper.reply_node_id else {
            return Ok(None);
        };
        let given = self.get_setting(&format!("node:{reply}"), GIVEN_TO)?;
        Ok(given.and_then(|v| serde_json::from_value(v).ok()))
    }

    pub(crate) fn give(&self, helpers: &[&Agent], to: NodeId) -> DbResult<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        for reply in helpers.iter().filter_map(|a| a.reply_node_id) {
            tx.execute(
                "UPDATE settings SET value_json = json_insert(value_json, '$[#]', ?3)
                 WHERE scope = 'node:' || ?1 AND key = ?2
                   AND ?3 NOT IN (SELECT value FROM json_each(value_json))",
                params![reply, GIVEN_TO, to],
            )?;
        }
        tx.commit()
    }

    pub(crate) fn refile_agent(&self, id: AgentId, parent: NodeId) -> DbResult<()> {
        self.db().execute(
            "UPDATE agents SET parent_node_id = ?2 WHERE id = ?1",
            [id, parent],
        )?;
        Ok(())
    }

    pub(crate) fn agent_nodes(&self, id: AgentId) -> DbResult<Vec<Node>> {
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

    pub(crate) fn agents_chat(&self, node: NodeId) -> DbResult<NodeId> {
        chat_of(&self.db(), node)
    }

    pub(crate) fn agents(&self, chat_id: NodeId) -> DbResult<Vec<Agent>> {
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

    pub(crate) fn end_agents(
        &self,
        node: Option<NodeId>,
        status: AgentStatus,
        now: i64,
    ) -> DbResult<Vec<Agent>> {
        let (started, whose) = match node {
            Some(_) => (
                format!(
                    "WITH RECURSIVE mine(id) AS (
                         SELECT ?1 UNION
                         SELECT n.id FROM mine JOIN agents a ON a.parent_node_id = mine.id
                                                            AND {IN_ITS_CLI}
                                               JOIN nodes n ON n.agent_id = a.id)"
                ),
                format!("parent_node_id IN mine AND {IN_ITS_CLI}"),
            ),
            None => (String::new(), "?1 IS NULL".to_owned()),
        };
        let db = self.db();
        let mut late = self.late();
        let running = match late.agents.is_empty() {
            true => "AND status = 'running'",
            false => "",
        };
        let mut stmt = db.prepare(&format!(
            "{started} SELECT {COLUMNS} FROM agents WHERE {whose} {running}"
        ))?;
        let rows = stmt.query_map([node], from_row)?;
        let mut ended = vec![];
        for row in rows.collect::<DbResult<Vec<_>>>()? {
            let mut agent = match late.agents.get(&row.id) {
                Some(newer) => filed(newer, &row),
                None => row,
            };
            if agent.status != AgentStatus::Running {
                continue;
            }
            agent.status = status;
            agent.ended_at = Some(now.max(agent.started_at));
            match write_late(&db, &agent) {
                Ok(()) => {
                    late.agents.remove(&agent.id);
                }
                Err(e) => {
                    eprintln!("clerse-daemon: could not save agent {}: {e}", agent.id);
                    late.agents.insert(agent.id, agent.clone());
                }
            }
            ended.push(agent);
        }
        Ok(ended)
    }
}

#[cfg(test)]
mod tests {
    use super::super::About;
    use super::*;
    use clerse_protocol::{
        NodeContent, NodeStatus, ProjectId, Role, TurnOptions, Writer, WrittenBy,
    };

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
            chat_id,
            stuck: Some("no answer".into()),
            asks_folder: true,
            ..Agent::started(1, parent_node_id, call, 1)
        }
    }

    fn root(s: &Store, reply: NodeId) -> NodeId {
        s.path(reply).unwrap()[0].id
    }

    #[test]
    fn an_agent_whose_answer_could_not_be_written_waits_no_longer() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("clerse.db")).unwrap();
        let p = s.add_project("/tmp/waits", "demo").unwrap().id;
        let parent = reply(&s, p, None, NodeContent::default());
        let a = s
            .save_agent(&agent(root(&s, parent), parent, "t1"), None)
            .unwrap();
        assert_eq!(s.agents_that_wait().unwrap(), std::slice::from_ref(&a));
        let full = "CREATE TRIGGER full BEFORE UPDATE ON agents
                    BEGIN SELECT RAISE(ABORT, 'no room'); END;
                    CREATE TRIGGER full_too BEFORE INSERT ON agents
                    BEGIN SELECT RAISE(ABORT, 'no room'); END";
        s.db().execute_batch(full).unwrap();
        let answered = Agent {
            asks_folder: false,
            ..a
        };
        s.save_agent(&answered, None).unwrap();
        assert!(s.agents_that_wait().unwrap().is_empty());
    }

    fn note<'a>(head: NodeId, helper: AgentId, options: &'a TurnOptions) -> NewMessage<'a> {
        NewMessage {
            head,
            by: WrittenBy {
                writer: Writer::Clerse,
                chat: None,
                reply: None,
            },
            about: Some(About::HelperDone(helper)),
            text: "it is done",
            goes_along: false,
            options,
            attach: &[],
            schedule: None,
        }
    }

    #[test]
    fn an_end_is_stored_with_its_note_and_told_once() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("clerse.db")).unwrap();
        let p = s.add_project("/tmp/ends", "demo").unwrap().id;
        let parent = reply(&s, p, None, NodeContent::default());
        let (chat, options) = (root(&s, parent), TurnOptions::default());
        let a = s.save_agent(&agent(chat, parent, "t1"), None).unwrap();
        s.hide_table("agents", true);
        s.save_agent(&a, None).unwrap();
        s.hide_table("agents", false);
        let done = Agent {
            status: AgentStatus::Done,
            ..a
        };
        s.end_helper(&done, &note(chat, a.id, &options)).unwrap();
        assert_eq!(s.agent(a.id).unwrap().unwrap().status, AgentStatus::Done);
        let first = s.waiting_notes(chat).unwrap();
        assert!(matches!(first[..], [(_, About::HelperDone(id))] if id == a.id));

        s.end_helper(&done, &note(chat, a.id, &options)).unwrap();
        assert_eq!(s.waiting_notes(chat).unwrap(), first);
        s.remove_message(first[0].0).unwrap();
        s.end_helper(&done, &note(chat, a.id, &options)).unwrap();
        assert_eq!(s.waiting_notes(chat).unwrap(), []);
    }

    #[test]
    fn an_end_is_kept_when_its_note_cannot_be() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("clerse.db")).unwrap();
        let p = s.add_project("/tmp/ends", "demo").unwrap().id;
        let parent = reply(&s, p, None, NodeContent::default());
        let (chat, options) = (root(&s, parent), TurnOptions::default());
        let a = s.save_agent(&agent(chat, parent, "t1"), None).unwrap();
        s.hide_table("messages", true);
        let done = Agent {
            status: AgentStatus::Done,
            ..a
        };
        s.end_helper(&done, &note(chat, a.id, &options)).unwrap();
        s.hide_table("messages", false);
        assert_eq!(s.agent(a.id).unwrap().unwrap().status, AgentStatus::Done);
        assert_eq!(s.waiting_notes(chat).unwrap(), []);
    }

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
        let report = s.cost_report(1, &jiff::Zoned::now()).unwrap();
        let by_chat: Vec<_> = report
            .by_chat
            .iter()
            .map(|c| (c.root_node, c.usd))
            .collect();
        assert_eq!(by_chat, [(chat, 1.5)]);
        assert_eq!(report.turns_without_cost, 0);

        let linked = Agent {
            child_node_id: Some(root(&s, child)),
            reply_node_id: Some(child),
            ..a
        };
        assert_eq!(s.save_agent(&linked, None).unwrap().id, id);
        assert_eq!(s.agents(chat).unwrap(), [Agent { id, ..linked }]);
        s.soft_delete_node(chat).unwrap();
        s.purge_deleted(i64::MAX).unwrap();
        assert!(s.get_node(child).unwrap().is_none());
        assert!(s.agents(chat).unwrap().is_empty());
    }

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

        let report = s.cost_report(1, &jiff::Zoned::now()).unwrap();
        let by_chat: Vec<_> = (report.by_chat.iter())
            .map(|c| (c.root_node, c.usd))
            .collect();
        assert_eq!(by_chat, [(chat, 3.0)]);

        s.clear_window(chat, 1, &[], &[branch.unwrap()], 0).unwrap();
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

    #[test]
    fn an_agent_with_a_turn_of_its_own_is_not_ended_with_its_reply() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("clerse.db")).unwrap();
        let p = s.add_project("/tmp/own", "demo").unwrap().id;
        let parent = reply(&s, p, None, NodeContent::default());
        let ours = Agent {
            project_id: p,
            account_id: Some(1),
            ..agent(0, parent, "ours")
        };
        let task = NodeContent {
            text: "count".into(),
            ..Default::default()
        };
        let (ours, task, run) = (s.insert_agent(&ours, task, NodeContent::default())).unwrap();
        assert_eq!(ours.child_node_id, Some(task.id));
        assert_eq!((run.parent_id, run.account_id), (Some(task.id), 1));
        assert_eq!(run.status, NodeStatus::Streaming);
        assert_eq!(s.agent(ours.id).unwrap().as_ref(), Some(&ours));
        assert_eq!(s.agent_nodes(ours.id).unwrap(), [task, run.clone()]);
        let theirs = s.save_agent(&agent(0, parent, "theirs"), None).unwrap();
        let inner = s.save_agent(&agent(0, run.id, "inner"), None).unwrap();

        let ids = |list: Vec<Agent>| list.iter().map(|a| a.id).collect::<Vec<_>>();
        let end = |node| ids(s.end_agents(node, AgentStatus::Stopped, 5).unwrap());
        assert_eq!(end(Some(parent)), [theirs.id]);
        assert_eq!(end(Some(run.id)), [inner.id]);
        assert_eq!(end(None), [ours.id]);
    }

    #[test]
    fn a_helper_keeps_every_reply_that_has_its_result_once() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("clerse.db")).unwrap();
        let p = s.add_project("/tmp/given", "demo").unwrap().id;
        let parent = reply(&s, p, None, NodeContent::default());
        let start = |call| {
            let helper = Agent {
                project_id: p,
                account_id: Some(1),
                ..agent(0, parent, call)
            };
            let empty = NodeContent::default;
            s.insert_agent(&helper, empty(), empty()).unwrap().0
        };
        let [a, b, older] = ["a", "b", "older"].map(start);
        let scope = format!("node:{}", older.reply_node_id.unwrap());
        let noted = "DELETE FROM settings WHERE scope = ?1 AND key = 'given_to'";
        assert_eq!(s.db().execute(noted, [scope]).unwrap(), 1);
        let given = |helper| s.given_to(helper).unwrap();
        assert_eq!((given(&a), given(&older)), (Some(vec![]), None));
        s.give(&[&a, &older], 7).unwrap();
        s.give(&[&a, &b], 8).unwrap();
        s.give(&[&a], 7).unwrap();
        assert_eq!(given(&a), Some(vec![7, 8]));
        assert_eq!((given(&b), given(&older)), (Some(vec![8]), None));
    }

    #[test]
    fn a_branch_that_becomes_a_chat_takes_its_agents() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("clerse.db")).unwrap();
        let p = s.add_project("/tmp/detach", "demo").unwrap().id;
        let first = reply(&s, p, None, NodeContent::default());
        let chat = root(&s, first);
        let branch = reply(&s, p, Some(first), NodeContent::default());
        let head = s.get_node(branch).unwrap().unwrap().parent_id.unwrap();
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

        s.clear_window(chat, 1, &[], &[head], 0).unwrap();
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
        s.clear_window(chat, 2, &[], &[at_first], 0).unwrap();
        assert_eq!(calls(chat), ["stays"]);
        assert_eq!(calls(at_first), ["nested"]);
    }
}
