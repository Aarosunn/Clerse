use super::clear::window_head;
use super::erased_plans::{ROOT_BRANCHES, messages_of_chat};
use super::views::keep_newest_for_cards_under;
use super::wipe::{Leaves, leaves_on};
use super::{
    DbResult, FirstRepos, LiveText, Snapshot, Store, Unsaved, attempts, chat_of, done_on,
    enum_from_row, enum_str, mark_head_on, now_ms, overlaid, projects, repos, to_json, why_unsaved,
};
use clerse_protocol::{
    AccountId, AgentId, ChatNodes, FIRST_ACCOUNT, Node, NodeContent, NodeId, NodeStatus,
    PermissionMode, PermissionOutcome, ProjectId, Role,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::HashSet;
use std::path::PathBuf;

const SESSION_COST_BASE: &str = "SELECT (
    SELECT json_extract(content_json, '$.session_cost_usd') AS total
    FROM nodes WHERE claude_session_id = ?1 AND (total IS NOT NULL OR last_message_uuid IS NOT NULL)
    ORDER BY id DESC LIMIT 1)";

const ENDS_SESSION: &str = "SELECT
    NOT EXISTS (SELECT 1 FROM nodes WHERE claude_session_id = ?2 AND id > ?1)
    AND NOT EXISTS (SELECT 1 FROM asides WHERE claude_session_id = ?2)
    AND NOT EXISTS (SELECT 1 FROM nodes message JOIN nodes answer ON answer.parent_id = message.id
                    WHERE message.parent_id = ?1 AND answer.role = 'assistant'
                      AND answer.claude_session_id IS NULL AND answer.id IS NOT ?3
                      AND answer.account_id = (SELECT account_id FROM nodes WHERE id = ?1))";

pub(crate) enum Starts {
    Branch(PermissionMode),
    Chat(FirstRepos),
}

impl Store {
    #[cfg(test)]
    pub(crate) fn insert_node(
        &self,
        project_id: ProjectId,
        parent_id: Option<NodeId>,
        role: Role,
        status: NodeStatus,
        content: NodeContent,
    ) -> DbResult<Node> {
        self.insert_node_as(None, project_id, parent_id, role, status, content)
    }

    #[cfg(test)]
    pub(crate) fn insert_node_as(
        &self,
        account: Option<AccountId>,
        project_id: ProjectId,
        parent_id: Option<NodeId>,
        role: Role,
        status: NodeStatus,
        content: NodeContent,
    ) -> DbResult<Node> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let node = insert_node_on(&tx, account, project_id, parent_id, role, status, content)?;
        tx.commit()?;
        Ok(node)
    }

    pub(crate) fn insert_draft(
        &self,
        account: Option<AccountId>,
        project_id: ProjectId,
        parent_id: Option<NodeId>,
        content: NodeContent,
        starts: Starts,
    ) -> DbResult<Node> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let (user, draft) = (Role::User, NodeStatus::Draft);
        let node = insert_node_on(&tx, account, project_id, parent_id, user, draft, content)?;
        match starts {
            Starts::Branch(mode) => mark_head_on(&tx, node.id, mode)?,
            Starts::Chat(first) => repos::begin_on(&tx, project_id, node.id, &first)?,
        }
        done_on(&tx, &["branch.create"], &[node.id])?;
        tx.commit()?;
        Ok(node)
    }

    pub(crate) fn save_node(&self, node: &Node) -> DbResult<()> {
        let db = self.db();
        if self.is_erased_node(node.id) {
            return Ok(());
        }
        let saved = save_node_on(&db, node);
        match &saved {
            Ok(()) => {
                self.live().remove(&node.id);
                self.save_late(&db);
            }
            Err(e) => {
                let unsaved = Some(Unsaved {
                    node: node.clone(),
                    why: why_unsaved(&db, e),
                });
                let whole = LiveText {
                    unsaved,
                    ..Default::default()
                };
                self.live().insert(node.id, whole);
            }
        }
        saved
    }

    pub(crate) fn patch_node<E>(
        &self,
        id: NodeId,
        f: impl FnOnce(&mut Node) -> Result<(), E>,
    ) -> DbResult<Option<Result<Node, E>>> {
        self.patch_node_inner(id, false, f)
    }

    pub(crate) fn patch_visible_node<E>(
        &self,
        id: NodeId,
        f: impl FnOnce(&mut Node) -> Result<(), E>,
    ) -> DbResult<Option<Result<Node, E>>> {
        self.patch_node_inner(id, true, f)
    }

    fn patch_node_inner<E>(
        &self,
        id: NodeId,
        require_visible: bool,
        f: impl FnOnce(&mut Node) -> Result<(), E>,
    ) -> DbResult<Option<Result<Node, E>>> {
        let mut db = self.db();
        if self.is_erased_node(id) || require_visible && is_hidden_db(&db, id)? {
            return Ok(None);
        }
        let Some(mut node) = db
            .query_row(&format!("{NODE_SELECT} WHERE id = ?1"), [id], node_from_row)
            .optional()?
        else {
            return Ok(None);
        };
        node = self.overlay(node);
        let before = node.clone();
        if let Err(e) = f(&mut node) {
            return Ok(Some(Err(e)));
        }
        if before != node {
            let asked_by = ["chat.update", "chat.canvas", "reply.update", "branch.dock"];
            let tx = db.transaction()?;
            save_node_on(&tx, &node)?;
            done_on(&tx, &asked_by, &[])?;
            tx.commit()?;
            self.live().remove(&id);
        }
        Ok(Some(Ok(node)))
    }

    pub(crate) fn set_resume_point(&self, id: NodeId, uuid: &str) -> DbResult<()> {
        self.db().execute(
            "UPDATE nodes SET last_message_uuid = ?2 WHERE id = ?1",
            params![id, uuid],
        )?;
        Ok(())
    }

    pub(crate) fn resume_point(&self, id: NodeId) -> DbResult<Option<String>> {
        resume_point_on(&self.db(), id)
    }

    /// Nothing of ours came after `reply` in `session`, for all we know (ADR 0045).
    pub(crate) fn ends_session(
        &self,
        reply: NodeId,
        session: &str,
        but_for: Option<NodeId>,
    ) -> DbResult<bool> {
        ends_session_on(&self.db(), reply, session, but_for)
    }

    /// The CLI's total is the session's, and a fork takes it over (ADR 0009, 0045). `None`: not known.
    pub(crate) fn session_cost_base(&self, sid: &str) -> DbResult<Option<f64>> {
        self.db().query_row(SESSION_COST_BASE, [sid], |r| r.get(0))
    }

    pub(crate) fn get_node(&self, id: NodeId) -> DbResult<Option<Node>> {
        self.node_on(&self.db(), id).optional()
    }

    pub(super) fn node_on(&self, db: &Connection, id: NodeId) -> DbResult<Node> {
        let n = db
            .prepare_cached(&format!("{NODE_SELECT} WHERE id = ?1"))?
            .query_row([id], node_from_row)?;
        Ok(self.overlay(n))
    }

    #[cfg(test)]
    pub(crate) fn list_visible_nodes(&self, project_id: ProjectId) -> DbResult<Vec<Node>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "{GONE} {NODE_SELECT} WHERE project_id = ?1 AND agent_id IS NULL AND id NOT IN gone"
        ))?;
        stmt.query_map([project_id], node_from_row)?
            .map(|n| n.map(|n| self.overlay(n)))
            .collect()
    }

    pub(crate) fn each_visible_node(
        &self,
        project_id: ProjectId,
        f: impl FnMut(Node),
    ) -> DbResult<()> {
        let snapshot = self.snapshot()?;
        let ids = visible_in_preorder(&snapshot.db, project_id)?;
        snapshot.each_node(&ids, f)
    }

    pub(crate) fn chat_nodes(&self, node: NodeId) -> DbResult<Option<ChatNodes>> {
        let snapshot = self.snapshot()?;
        let db = &snapshot.db;
        let project = "SELECT project_id FROM nodes WHERE id = ?1";
        let project = db.query_row(project, [node], |r| r.get(0)).optional()?;
        let mut ids = match project {
            Some(project) => visible_in_preorder(db, project)?,
            None => return Ok(None),
        };
        if !ids.contains(&node) {
            return Ok(None);
        }
        let chat_id = chat_of(db, node)?;
        let messages = messages_of_chat(db, chat_id)?;
        let of_chat: HashSet<NodeId> = messages.iter().map(|m| m.id).collect();
        ids.retain(|id| of_chat.contains(id));
        let mut nodes = Vec::with_capacity(ids.len());
        snapshot.each_node(&ids, |n| nodes.push(n))?;
        Ok(Some(ChatNodes { chat_id, nodes }))
    }

    pub(crate) fn each_reply_that_names(
        &self,
        names: &[String],
        mut f: impl FnMut(NodeId, Node, PathBuf),
    ) -> DbResult<()> {
        let snapshot = self.snapshot()?;
        let db = &snapshot.db;
        let ids: Vec<NodeId> = (db.prepare(REPLIES_THAT_NAME)?)
            .query_map([to_json(&names)], |r| r.get(0))?
            .collect::<DbResult<_>>()?;
        let mut failed = Ok(());
        snapshot.each_node(&ids, |reply| match chat_and_folder(db, &reply) {
            Ok(Some((chat, folder))) => f(chat, reply, folder),
            Ok(None) => {}
            Err(e) => failed = Err(e),
        })?;
        failed
    }

    pub(crate) fn each_reply_at_work(
        &self,
        mut f: impl FnMut(Option<NodeId>, Node, PathBuf),
    ) -> DbResult<()> {
        let snapshot = self.snapshot()?;
        let db = &snapshot.db;
        let ids: Vec<NodeId> = (db.prepare(REPLIES_AT_WORK)?)
            .query_map([], |r| r.get(0))?
            .collect::<DbResult<_>>()?;
        let mut failed = Ok(());
        let of = |reply: &Node| Ok((window_of(db, reply)?, folder_of(db, reply)?));
        snapshot.each_node(&ids, |reply| match of(&reply) {
            Ok((chat, folder)) => f(chat, reply, folder),
            Err(e) => failed = Err(e),
        })?;
        failed
    }

    pub(crate) fn running_since(&self, project_id: ProjectId) -> DbResult<Option<i64>> {
        let db = self.db();
        let over: Vec<NodeId> = (self.live().values())
            .filter_map(|l| l.unsaved.as_ref())
            .filter(|u| u.node.status != NodeStatus::Streaming)
            .map(|u| u.node.id)
            .collect();
        let running: Vec<(NodeId, i64)> = db
            .prepare_cached(RUNNING)?
            .query_map([project_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<DbResult<_>>()?;
        for (id, since) in running {
            if !over.contains(&id) && !is_hidden_db(&db, id)? {
                return Ok(Some(since));
            }
        }
        Ok(None)
    }

    pub(crate) fn subtree(&self, id: NodeId) -> DbResult<Vec<Node>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "WITH RECURSIVE sub(id) AS (
                 SELECT ?1 UNION SELECT n.id FROM nodes n JOIN sub ON n.parent_id = sub.id)
             {NODE_SELECT} WHERE id IN sub"
        ))?;
        stmt.query_map([id], node_from_row)?
            .map(|n| n.map(|n| self.overlay(n)))
            .collect()
    }

    pub(crate) fn visible_under(&self, id: NodeId) -> DbResult<Vec<NodeId>> {
        let db = self.db();
        if is_hidden_db(&db, id)? {
            return Ok(vec![]);
        }
        db.prepare_cached(VISIBLE_UNDER)?
            .query_map([id], |r| r.get(0))?
            .collect()
    }

    pub(crate) fn made_at(&self, messages: &[NodeId]) -> DbResult<Vec<NodeId>> {
        made_at_on(&self.db(), messages)
    }

    pub(crate) fn is_hidden(&self, id: NodeId) -> DbResult<bool> {
        is_hidden_db(&self.db(), id)
    }

    pub(crate) fn soft_delete_node(&self, id: NodeId) -> DbResult<bool> {
        let mut db = self.db();
        let tx = db.transaction()?;
        keep_newest_for_cards_under(&tx, id)?;
        let deleted = hide_on(&tx, id, now_ms())?;
        done_on(&tx, &["node.delete"], &[])?;
        tx.commit()?;
        Ok(deleted)
    }

    pub(crate) fn restore_node(&self, id: NodeId) -> DbResult<bool> {
        let mut db = self.db();
        let only_undo = "SELECT EXISTS (SELECT 1 FROM wipes WHERE chat_id = ?1)";
        let first = attempts::first_attempt(&db, id)?;
        let only_undo: bool = db.query_row(only_undo, [first], |r| r.get(0))?;
        if only_undo || leaves_on(&db, first)? == Leaves::Nothing {
            return Ok(false);
        }
        let tx = db.transaction()?;
        let is_back = restore_on(&tx, id)?;
        done_on(&tx, &["node.restore"], &[])?;
        tx.commit()?;
        Ok(is_back)
    }

    pub(crate) fn fail_streaming_nodes(&self) -> DbResult<usize> {
        let stuck: Vec<Node> = {
            let db = self.db();
            let mut stmt = db.prepare(&format!("{NODE_SELECT} WHERE status = 'streaming'"))?;
            stmt.query_map([], node_from_row)?
                .collect::<DbResult<_>>()?
        };
        for mut n in stuck.iter().cloned() {
            let last_saved =
                self.db()
                    .query_row("SELECT updated_at FROM nodes WHERE id = ?1", [n.id], |r| {
                        r.get(0)
                    })?;
            end_thinking(&mut n.content, last_saved);
            n.status = NodeStatus::Error;
            n.content.error = Some("daemon restarted mid-turn".into());
            n.content.end = Some(clerse_protocol::EndReason::DaemonRestarted);
            cancel_pending(&mut n.content);

            self.save_node(&n)?;
        }
        Ok(stuck.len())
    }
}

impl Snapshot {
    fn each_node(&self, ids: &[NodeId], mut f: impl FnMut(Node)) -> DbResult<()> {
        let Snapshot { db, live, coming } = self;
        let mut read = db.prepare_cached(&format!("{NODE_SELECT} WHERE id = ?1"))?;
        for id in ids {
            f(overlaid(live, coming, read.query_row([id], node_from_row)?));
        }
        Ok(())
    }
}

fn visible_in_preorder(db: &Connection, project_id: ProjectId) -> DbResult<Vec<NodeId>> {
    let ids: Vec<(NodeId, Option<NodeId>)> = db
        .prepare(&format!(
            "{GONE} SELECT id, parent_id FROM nodes
             WHERE project_id = ?1 AND agent_id IS NULL AND id NOT IN gone"
        ))?
        .query_map([project_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<DbResult<_>>()?;
    let in_order = clerse_protocol::preorder_of(&ids);
    Ok(in_order.into_iter().map(|(i, _)| ids[i].0).collect())
}

fn chat_and_folder(db: &Connection, reply: &Node) -> DbResult<Option<(NodeId, PathBuf)>> {
    let folder = folder_of(db, reply)?;
    Ok(window_of(db, reply)?.map(|chat| (chat, folder)))
}

fn window_of(db: &Connection, reply: &Node) -> DbResult<Option<NodeId>> {
    let mut started_by = reply.id;
    while let Some(agent) = agent_of(db, started_by)? {
        let starter = "SELECT parent_node_id FROM agents WHERE id = ?1";
        started_by = db.query_row(starter, [agent], |r| r.get(0))?;
    }
    window_head(db, started_by)
}

fn folder_of(db: &Connection, reply: &Node) -> DbResult<PathBuf> {
    let project = projects::project_on(db, reply.project_id)?;
    let repos = repos::asked_with(db, reply.id)?;
    Ok(repos::works_in(&project, repos.as_deref()).to_owned())
}

pub(super) const NODE_SELECT: &str = "SELECT id, project_id, parent_id, role, status, content_json,
    claude_session_id, created_at, session_epoch,
    (SELECT we.session_epoch FROM window_epochs we WHERE we.window_head = nodes.id), account_id,
    resend_of, replaced, agent_id FROM nodes";

const GONE: &str = "WITH RECURSIVE gone(id) AS (
    SELECT id FROM nodes WHERE project_id = ?1 AND deleted_at IS NOT NULL
    UNION SELECT n.id FROM nodes n JOIN gone g ON n.parent_id = g.id)";

const REPLIES_THAT_NAME: &str = "WITH RECURSIVE gone(id) AS (
    SELECT id FROM nodes WHERE deleted_at IS NOT NULL
    UNION SELECT n.id FROM gone g JOIN nodes n ON n.parent_id = g.id
    UNION SELECT n.id FROM gone g JOIN agents a ON a.parent_node_id = g.id
                                  JOIN nodes n ON n.agent_id = a.id),
    names(name, in_json) AS (
        SELECT value, substr(json_quote(value), 2, length(json_quote(value)) - 2) FROM json_each(?1))
    SELECT reply.id FROM nodes reply
        JOIN projects ON projects.id = reply.project_id
        LEFT JOIN nodes message ON message.id = reply.parent_id
    WHERE reply.role = 'assistant' AND reply.id NOT IN gone AND EXISTS (
        SELECT 1 FROM names WHERE instr(reply.content_json, in_json)
            OR instr(message.content_json, in_json) OR instr(projects.path, name))
    ORDER BY reply.id";

const REPLIES_AT_WORK: &str =
    "SELECT id FROM nodes WHERE role = 'assistant' AND status = 'streaming'
    UNION SELECT parent_node_id FROM shells WHERE status = 'running'
    UNION SELECT parent_node_id FROM agents WHERE status = 'running'";

const VISIBLE_UNDER: &str = "WITH RECURSIVE sub(id) AS (
    SELECT ?1 UNION ALL SELECT n.id FROM sub JOIN nodes n ON n.parent_id = sub.id
                        WHERE n.deleted_at IS NULL)
    SELECT id FROM sub";

const MADE_AT: &str = "messages(id) AS (SELECT value FROM json_each(?1)),
    below(id) AS (
        SELECT n.id FROM messages m JOIN nodes n ON n.parent_id = m.id WHERE n.resend_of IS NULL),
    beside(id) AS (
        SELECT n.id FROM messages JOIN nodes m ON m.id = messages.id
                         JOIN nodes n ON n.parent_id = coalesce(m.parent_id, m.made_from)
        WHERE n.resend_of IS NULL AND n.content_json ->> '$.branch_of' = m.id)
    SELECT id FROM below
    UNION SELECT id FROM root_branches WHERE made_at IN messages
    UNION SELECT id FROM beside
    ORDER BY id";

pub(super) fn resume_point_on(db: &Connection, id: NodeId) -> DbResult<Option<String>> {
    let point = "SELECT last_message_uuid FROM nodes WHERE id = ?1";
    let point = db.query_row(point, [id], |r| r.get(0)).optional()?;
    Ok(point.flatten())
}

pub(super) fn ends_session_on(
    db: &Connection,
    reply: NodeId,
    session: &str,
    but_for: Option<NodeId>,
) -> DbResult<bool> {
    db.prepare_cached(ENDS_SESSION)?
        .query_row(params![reply, session, but_for], |r| r.get(0))
}

pub(crate) fn cancel_pending(c: &mut NodeContent) {
    let now = now_ms();
    for p in c
        .tools
        .iter_mut()
        .filter_map(|t| t.permission.as_mut())
        .filter(|p| p.outcome == PermissionOutcome::Pending)
    {
        p.outcome = PermissionOutcome::Cancelled;
        p.resolved_at = Some(now.max(p.requested_at));
    }
}

pub(super) fn insert_node_on(
    db: &Connection,
    account: Option<AccountId>,
    project_id: ProjectId,
    parent_id: Option<NodeId>,
    role: Role,
    status: NodeStatus,
    mut content: NodeContent,
) -> DbResult<Node> {
    let now = now_ms();
    let account_id = match (account, parent_id) {
        (Some(a), _) => a,
        (None, Some(p)) => account_of(db, p)?,
        (None, None) => FIRST_ACCOUNT,
    };
    if let Some(of) = content.resend_of {
        let first = attempts::first_attempt(db, of)?;
        attempts::replace_all(db, first)?;
        content.resend_of = Some(first);
    }
    if let (None, Some(beside)) = (
        content.agent_id,
        parent_id.or(content.resend_of).or(content.branch_of),
    ) {
        content.agent_id = agent_of(db, beside)?;
    }
    db.execute(
        "INSERT INTO nodes (project_id, parent_id, role, status, content_json, created_at, updated_at, session_epoch, account_id, resend_of, agent_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?8, ?9, ?10)",
        params![
            project_id,
            parent_id,
            enum_str(&role),
            enum_str(&status),
            stored(&content),
            now,
            content.session_epoch as i64,
            account_id,
            content.resend_of,
            content.agent_id
        ],
    )?;
    Ok(Node {
        id: db.last_insert_rowid(),
        project_id,
        parent_id,
        role,
        status,
        content,
        account_id,
        claude_session_id: None,
        created_at: now,
    })
}

pub(crate) fn end_thinking(c: &mut NodeContent, at: i64) {
    if let Some(open) = (c.thinking.last_mut()).filter(|t| t.finished_at.is_none()) {
        open.finished_at = Some(at.max(open.started_at));
    }
}

fn stored(content: &NodeContent) -> String {
    let in_columns = content.resend_of.is_some()
        || content.replaced
        || content.agent_id.is_some()
        || content.session_epoch != 0
        || content.window_session_epoch.is_some();
    if !in_columns && content.coming.is_none() {
        return to_json(content);
    }
    to_json(&NodeContent {
        coming: None,
        resend_of: None,
        replaced: false,
        agent_id: None,
        session_epoch: 0,
        window_session_epoch: None,
        ..content.clone()
    })
}

pub(super) fn save_node_on(db: &Connection, node: &Node) -> DbResult<()> {
    db.execute(
        "UPDATE nodes SET status = ?2, content_json = ?3, claude_session_id = ?4, updated_at = ?5,
             account_id = ?6
         WHERE id = ?1",
        params![
            node.id,
            enum_str(&node.status),
            stored(&node.content),
            node.claude_session_id,
            now_ms(),
            node.account_id
        ],
    )?;
    Ok(())
}

pub(super) fn agent_of(db: &Connection, id: NodeId) -> DbResult<Option<AgentId>> {
    let of = "SELECT agent_id FROM nodes WHERE id = ?1";
    let agent = db.query_row(of, [id], |r| r.get(0)).optional()?;
    Ok(agent.flatten())
}

pub(super) fn account_of(db: &Connection, id: NodeId) -> DbResult<AccountId> {
    let a = db
        .query_row("SELECT account_id FROM nodes WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(a.unwrap_or(FIRST_ACCOUNT))
}

const RUNNING: &str = "SELECT id, created_at FROM nodes
     WHERE project_id = ?1 AND status = 'streaming' ORDER BY created_at";

pub(super) fn made_at_sql() -> String {
    format!("WITH {ROOT_BRANCHES}, {MADE_AT}")
}

pub(super) fn made_at_on(db: &Connection, messages: &[NodeId]) -> DbResult<Vec<NodeId>> {
    db.prepare_cached(&made_at_sql())?
        .query_map([to_json(&messages)], |r| r.get(0))?
        .collect()
}

pub(super) const HIDE: &str = "UPDATE nodes
    SET deleted_at = ?2, deleted_seq = (SELECT MAX(id) FROM nodes)
    WHERE COALESCE(resend_of, id) = (SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1)
      AND deleted_at IS NULL";

pub(super) fn hide_on(db: &Connection, id: NodeId, at: i64) -> DbResult<bool> {
    Ok(db.execute(HIDE, params![id, at])? > 0)
}

pub(super) const RESTORE: &str = "UPDATE nodes SET deleted_at = NULL, deleted_seq = NULL
    WHERE COALESCE(resend_of, id) = (SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1)
      AND deleted_at IS NOT NULL";

pub(super) fn restore_on(db: &Connection, id: NodeId) -> DbResult<bool> {
    Ok(db.execute(RESTORE, [id])? > 0)
}

pub(super) fn is_hidden_db(db: &Connection, id: NodeId) -> DbResult<bool> {
    db.prepare_cached(
        "WITH RECURSIVE up(parent_id, gone) AS (
             SELECT parent_id, deleted_at IS NOT NULL FROM nodes WHERE id = ?1
             UNION ALL SELECT n.parent_id, n.deleted_at IS NOT NULL
             FROM up JOIN nodes n ON n.id = up.parent_id)
         SELECT EXISTS(SELECT 1 FROM up WHERE gone)",
    )?
    .query_row([id], |r| r.get(0))
}

pub(super) fn node_from_row(r: &Row) -> DbResult<Node> {
    let mut content: NodeContent = serde_json::from_str(r.get_ref(5)?.as_str()?).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    })?;
    content.session_epoch = r.get::<_, i64>(8)? as u32;
    content.window_session_epoch = r.get::<_, Option<i64>>(9)?.map(|v| v as u32);
    content.resend_of = r.get(11)?;
    content.replaced = r.get(12)?;
    content.agent_id = r.get(13)?;
    Ok(Node {
        id: r.get(0)?,
        project_id: r.get(1)?,
        parent_id: r.get(2)?,
        role: enum_from_row(r, 3)?,
        status: enum_from_row(r, 4)?,
        content,
        account_id: r.get(10)?,
        claude_session_id: r.get(6)?,
        created_at: r.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::super::clear;
    use super::*;

    #[test]
    fn patch_node_edits_on_the_row_as_it_is_so_two_writers_keep_both_fields() {
        let dir = tempfile::tempdir().unwrap();
        let s = std::sync::Arc::new(Store::open(&dir.path().join("t.db")).unwrap());
        let p = s.add_project("/x", "x").unwrap();
        let n = s
            .insert_node(
                p.id,
                None,
                Role::User,
                NodeStatus::Done,
                NodeContent::default(),
            )
            .unwrap();
        let (a, b) = (s.clone(), s.clone());
        let id = n.id;
        let t1 = std::thread::spawn(move || {
            for i in 0..200 {
                let _ = a.patch_node(id, |n| {
                    n.content.title = Some(format!("t{i}"));
                    Ok::<(), ()>(())
                });
            }
        });
        let t2 = std::thread::spawn(move || {
            for i in 0..200 {
                let _ = b.patch_node(id, |n| {
                    n.content.collection = Some(format!("c{i}"));
                    Ok::<(), ()>(())
                });
            }
        });
        t1.join().unwrap();
        t2.join().unwrap();
        let got = s.get_node(id).unwrap().unwrap();
        assert_eq!(got.content.title.as_deref(), Some("t199"));
        assert_eq!(got.content.collection.as_deref(), Some("c199"));
        let r = s
            .patch_node(id, |n| {
                n.content.title = Some("never".into());
                Err("no")
            })
            .unwrap();
        assert_eq!(r.unwrap().unwrap_err(), "no");
        assert_eq!(
            s.get_node(id).unwrap().unwrap().content.title.as_deref(),
            Some("t199")
        );
        assert!(s.patch_node(999, |_| Ok::<(), ()>(())).unwrap().is_none());
    }

    #[test]
    fn what_the_row_has_in_columns_is_not_kept_twice_in_its_json() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.db")).unwrap();
        let p = s.add_project("/x", "x").unwrap().id;
        let first = s.insert_node(
            p,
            None,
            Role::User,
            NodeStatus::Done,
            NodeContent::default(),
        );
        let first = first.unwrap();
        let again = NodeContent {
            resend_of: Some(first.id),
            session_epoch: 3,
            text: "again".into(),
            ..NodeContent::default()
        };
        let mut again = s.insert_node(p, None, Role::User, NodeStatus::Done, again);
        let again = again.as_mut().unwrap();
        s.save_node(again).unwrap();
        let json = |id: NodeId| -> serde_json::Value {
            let row = s
                .db()
                .query_row("SELECT content_json FROM nodes WHERE id = ?1", [id], |r| {
                    r.get::<_, String>(0)
                });
            serde_json::from_str(&row.unwrap()).unwrap()
        };
        for id in [first.id, again.id] {
            let stored = json(id);
            for key in ["resend_of", "replaced", "agent_id", "session_epoch"] {
                assert!(stored.get(key).is_none(), "{key} in {stored}");
            }
        }
        assert_eq!(json(again.id)["text"], "again");
        let (first, again) = (s.get_node(first.id), s.get_node(again.id));
        let (first, again) = (first.unwrap().unwrap(), again.unwrap().unwrap());
        assert!(first.content.replaced, "from its column");
        assert_eq!(again.content.resend_of, Some(first.id));
        assert_eq!(again.content.session_epoch, 3);
    }

    #[test]
    fn nodes_one_at_a_time_are_the_visible_ones_in_tree_order() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.db")).unwrap();
        let p = s.add_project("/x", "x").unwrap().id;
        let add = |parent, role| {
            let content = NodeContent::default();
            let n = s.insert_node(p, parent, role, NodeStatus::Streaming, content);
            n.unwrap().id
        };
        let first = add(None, Role::User);
        let other = add(None, Role::User);
        let reply = add(Some(first), Role::Assistant);
        let gone = add(Some(reply), Role::User);
        add(Some(gone), Role::Assistant);
        assert!(s.soft_delete_node(gone).unwrap());
        s.append_live_text(reply, "so far", "so far");

        let mut got = vec![];
        s.each_visible_node(p, |n| got.push(n)).unwrap();
        let ids: Vec<_> = got.iter().map(|n| n.id).collect();
        assert_eq!(ids, [first, reply, other]);
        assert_eq!(got[1].content.text, "so far", "what is not saved yet too");
    }

    #[test]
    fn a_long_read_sees_one_moment_and_keeps_nobody_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("long.db")).unwrap();
        let p = s.add_project("/p", "p").unwrap().id;
        let add = |status| {
            let content = NodeContent::default();
            (s.insert_node(p, None, Role::Assistant, status, content)).unwrap()
        };
        let (first, mut second) = (add(NodeStatus::Done), add(NodeStatus::Streaming));
        s.append_live_text(second.id, "so far", "so far");
        let mut got = vec![];
        s.each_visible_node(p, |n| {
            if got.is_empty() {
                (second.content.text, second.status) = ("all".into(), NodeStatus::Done);
                s.save_node(&second).unwrap();
                add(NodeStatus::Done);
            }
            got.push((n.id, n.content.text));
        })
        .unwrap();
        assert_eq!(
            got,
            [(first.id, String::new()), (second.id, "so far".into())]
        );
        assert_eq!(s.list_visible_nodes(p).unwrap().len(), 3);
    }

    #[test]
    fn a_reply_ends_its_session_unless_something_may_have_been_said_there_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("ends.db")).unwrap();
        let p = s.add_project("/x", "x").unwrap().id;
        let add = |parent, role, session: Option<&str>| {
            let mut n =
                (s.insert_node(p, parent, role, NodeStatus::Done, Default::default())).unwrap();
            n.claude_session_id = session.map(str::to_owned);
            s.save_node(&n).unwrap();
            n.id
        };
        let answered = |after, session| {
            let message = add(after, Role::User, None);
            add(Some(message), Role::Assistant, session)
        };
        let first = answered(None, Some("s"));
        assert!(s.ends_session(first, "s", None).unwrap());
        answered(Some(first), Some("copy"));
        add(Some(first), Role::User, None);
        assert!(
            s.ends_session(first, "s", None).unwrap(),
            "a copy and a draft"
        );

        let second = answered(Some(first), Some("s"));
        s.soft_delete_node(second).unwrap();
        assert!(
            !s.ends_session(first, "s", None).unwrap(),
            "though it is deleted"
        );
        assert!(s.ends_session(second, "s", None).unwrap());
        let lost = answered(Some(second), None);
        assert!(s.ends_session(second, "s", Some(lost)).unwrap());
        assert!(
            !s.ends_session(second, "s", None).unwrap(),
            "an answer that was lost"
        );

        let third = answered(Some(second), Some("s"));
        let others = answered(Some(third), None);
        let of = |account| {
            (s.db().execute(
                "UPDATE nodes SET account_id = ?1 WHERE id = ?2",
                [account, others],
            ))
            .unwrap();
        };
        let codex = crate::data::store::AccountRow {
            id: 0,
            driver: clerse_protocol::Driver::Codex,
            name: "b".into(),
            bin: None,
            config_dir: None,
        };
        let another = s.add_account(&codex).unwrap();
        of(another);
        assert!(
            s.ends_session(third, "s", None).unwrap(),
            "another account never writes there"
        );
        of(clerse_protocol::FIRST_ACCOUNT);
        assert!(!s.ends_session(third, "s", None).unwrap());

        let aside = s.insert_aside(p, None, None, "why?").unwrap();
        s.set_aside_session(aside.id, "asked").unwrap();
        let (message, reply) = (NodeContent::default(), NodeContent::default());
        let mode = clerse_protocol::PermissionMode::default();
        let (_, reply) =
            (s.insert_aside_branch(&aside, first, (message, &[]), reply, "asked".into(), mode))
                .unwrap();
        assert!(
            !s.ends_session(reply.id, "asked", None).unwrap(),
            "a side question's, also in its own branch"
        );
    }

    #[test]
    fn every_session_that_a_row_of_ours_names_is_known_though_the_row_is_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("known.db")).unwrap();
        assert_eq!(s.known_sessions().unwrap(), HashSet::new());
        let p = s.add_project("/x", "x").unwrap().id;
        let answered = |message: NodeContent, session: Option<&str>| {
            let message = s.insert_node(p, None, Role::User, NodeStatus::Done, message);
            let message = message.unwrap().id;
            let (role, status) = (Role::Assistant, NodeStatus::Streaming);
            let mut n =
                (s.insert_node(p, Some(message), role, status, Default::default())).unwrap();
            n.claude_session_id = session.map(str::to_owned);
            s.save_node(&n).unwrap();
            message
        };
        answered(NodeContent::default(), Some("runs"));
        answered(NodeContent::default(), None);
        let first = answered(NodeContent::default(), Some("replaced"));
        let again = NodeContent {
            resend_of: Some(first),
            ..Default::default()
        };
        answered(again, Some("again"));
        assert!(s.get_node(first).unwrap().unwrap().content.replaced);
        let deleted = answered(NodeContent::default(), Some("deleted"));
        assert!(s.soft_delete_node(deleted).unwrap());
        let aside = s.insert_aside(p, None, None, "why?").unwrap();
        s.set_aside_session(aside.id, "aside").unwrap();
        s.insert_aside(p, None, None, "not begun").unwrap();
        s.record_replaced_session(clerse_protocol::FIRST_ACCOUNT, "cleared", "/x", 1)
            .unwrap();
        let known = ["runs", "replaced", "again", "deleted", "aside", "cleared"];
        assert_eq!(s.known_sessions().unwrap(), known.map(str::to_owned).into());
    }

    fn query_plan(db: &Connection, sql: &str, arg: &dyn rusqlite::ToSql) -> Vec<String> {
        db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map([arg], |r| r.get(3))
            .unwrap()
            .collect::<DbResult<_>>()
            .unwrap()
    }

    #[test]
    fn the_tree_walks_and_the_session_lookup_use_an_index() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("walks.db")).unwrap();
        s.db()
            .execute_batch(
                r#"INSERT INTO projects (id, path, name, created_at) VALUES (1, '/x', 'x', 0);
               INSERT INTO nodes (id, project_id, parent_id, role, status, content_json,
                                  claude_session_id, created_at, updated_at)
               VALUES (1, 1, NULL, 'user', 'done', '{"text":"q"}', NULL, 1, 1),
                      (2, 1, 1, 'assistant', 'done', '{"session_cost_usd":0.5}', 's', 2, 2),
                      (3, 1, 2, 'user', 'done', '{"text":"u"}', NULL, 3, 3);"#,
            )
            .unwrap();
        let line: Vec<NodeId> = s.window_line(1).unwrap().iter().map(|n| n.id).collect();
        assert_eq!(line, [1, 2, 3]);
        assert_eq!(s.line_tip(3).unwrap(), Some(2));
        assert_eq!(s.session_cost_base("s").unwrap(), Some(0.5));
        assert_eq!(s.session_cost_base("other").unwrap(), None);
        let of_the_session = |total: Option<f64>, point: Option<&str>| {
            let node = s.insert_node(
                1,
                Some(3),
                Role::Assistant,
                NodeStatus::Done,
                NodeContent {
                    session_cost_usd: total,
                    ..Default::default()
                },
            );
            let node = Node {
                claude_session_id: Some("s".into()),
                ..node.unwrap()
            };
            s.save_node(&node).unwrap();
            if let Some(point) = point {
                s.set_resume_point(node.id, point).unwrap();
            }
            s.session_cost_base("s").unwrap()
        };
        assert_eq!(of_the_session(None, None), Some(0.5), "it never ended");
        assert_eq!(of_the_session(None, Some("a")), None, "from the terminal");
        assert_eq!(of_the_session(Some(0.9), Some("b")), Some(0.9));

        let db = s.db();
        for (sql, arg, index) in [
            (
                clear::WINDOW_CHILDREN,
                &1 as &dyn rusqlite::ToSql,
                "nodes_by_parent",
            ),
            (clear::WINDOW_UP, &1, "nodes_by_parent"),
            (clear::WINDOW_DOWN, &1, "nodes_by_parent"),
            (attempts::ATTEMPTS, &1, "nodes_by_first_attempt"),
            (attempts::STANDING, &1, "nodes_standing"),
            (SESSION_COST_BASE, &"s", "nodes_by_session"),
        ] {
            let plan = query_plan(&db, sql, arg);
            assert!(
                plan.iter().any(|l| l.contains(&format!("INDEX {index} "))),
                "{index} unused: {plan:?}\n{sql}"
            );
            let queue = ["SCAN up", "SCAN line", "SCAN CONSTANT ROW"];
            assert!(
                (plan.iter()).all(|l| !l.starts_with("SCAN ") || queue.contains(&l.as_str())),
                "unexpected scan: {plan:?}\n{sql}"
            );
        }
    }

    #[test]
    fn a_kept_statement_is_prepared_once_whatever_is_bound_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("kept.db")).unwrap();
        let db = s.db();
        for sql in [
            clear::WINDOW_CHILDREN,
            attempts::ATTEMPTS,
            attempts::STANDING,
        ] {
            let mut stmt = db.prepare(sql).unwrap();
            for id in 1..=5 {
                stmt.query([id]).unwrap().next().unwrap();
            }
            let again = stmt.get_status(rusqlite::StatementStatus::RePrepare);
            assert_eq!(again, 0, "{sql}");
        }
    }

    #[test]
    fn a_project_runs_since_its_oldest_reply_that_is_not_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("runs.db")).unwrap();
        let p = s.add_project("/p", "p").unwrap().id;
        let running_reply = |at: i64| {
            let content = NodeContent::default;
            let (user, done, runs) = (Role::User, NodeStatus::Done, NodeStatus::Streaming);
            let root = s.insert_node(p, None, user, done, content()).unwrap().id;
            let reply = (s.insert_node(p, Some(root), Role::Assistant, runs, content())).unwrap();
            let sql = "UPDATE nodes SET created_at = ?2 WHERE id = ?1";
            s.db().execute(sql, [reply.id, at]).unwrap();
            (root, reply.id)
        };
        assert_eq!(s.running_since(p).unwrap(), None);
        let (_, newer) = running_reply(20);
        let (root, _) = running_reply(10);
        assert_eq!(s.running_since(p).unwrap(), Some(10));
        assert_eq!(s.running_since(p + 1).unwrap(), None, "another project");
        s.soft_delete_node(root).unwrap();
        assert_eq!(s.running_since(p).unwrap(), Some(20), "under a deleted one");
        s.soft_delete_node(newer).unwrap();
        assert_eq!(s.running_since(p).unwrap(), None);
    }
}
