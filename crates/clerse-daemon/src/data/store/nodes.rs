//! The `nodes` table: the messages of the DAG, as they are made, read, changed and deleted.

use super::{
    DbResult, LiveText, Snapshot, Store, Unsaved, attempts, enum_from_row, enum_str, mark_head_on,
    now_ms, overlaid, to_json, why_unsaved,
};
use clerse_protocol::{
    AccountId, FIRST_ACCOUNT, Node, NodeContent, NodeId, NodeStatus, PermissionMode,
    PermissionOutcome, ProjectId, Role,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

/// [`Store::session_cost_base`]'s query, run on every turn: uses the `nodes(claude_session_id)`
/// index.
const SESSION_COST_BASE: &str = "SELECT MAX(json_extract(content_json, '$.session_cost_usd'))
     FROM nodes WHERE claude_session_id = ?1";

impl Store {
    // ---------- nodes ----------

    /// A new node on its parent's account (a root: [`FIRST_ACCOUNT`]).
    #[cfg(test)]
    pub fn insert_node(
        &self,
        project_id: ProjectId,
        parent_id: Option<NodeId>,
        role: Role,
        status: NodeStatus,
        content: NodeContent,
    ) -> DbResult<Node> {
        self.insert_node_as(None, project_id, parent_id, role, status, content)
    }

    /// A new node on `account`; `None` = its parent's. With `content.resend_of` (any attempt at
    /// the message) it is a new attempt, and stands in the message's place. What is added to an
    /// agent's own chat (a message, an attempt, a branch, one beside its first message too)
    /// belongs to that agent too.
    pub fn insert_node_as(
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

    /// A new draft, and with `starts` the mark that it is the head of a window of its own, in that
    /// mode: both or none. Else as [`Self::insert_node_as`].
    pub fn insert_draft(
        &self,
        account: Option<AccountId>,
        project_id: ProjectId,
        parent_id: Option<NodeId>,
        content: NodeContent,
        starts: Option<PermissionMode>,
    ) -> DbResult<Node> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let (user, draft) = (Role::User, NodeStatus::Draft);
        let node = insert_node_on(&tx, account, project_id, parent_id, user, draft, content)?;
        if let Some(mode) = starts {
            mark_head_on(&tx, node.id, mode)?;
        }
        tx.commit()?;
        Ok(node)
    }

    /// Writes the mutable fields (status, content, account, session id) of `node`. If that fails it
    /// is kept in memory ([`Self::unsaved`]) and written with the next save that works.
    pub fn save_node(&self, node: &Node) -> DbResult<()> {
        let db = self.db();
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

    /// Read, change and write node `id` under ONE hold of the store lock, so two writers (the
    /// agent's title and an owner's edit, a draft being sent) cannot overwrite each other's field.
    /// `Ok(None)`: no such node. The closure's `Err` leaves the row untouched. A row is written
    /// only if the closure changed it.
    pub fn patch_node<E>(
        &self,
        id: NodeId,
        f: impl FnOnce(&mut Node) -> Result<(), E>,
    ) -> DbResult<Option<Result<Node, E>>> {
        self.patch_node_inner(id, false, f)
    }

    /// Like [`Self::patch_node`], but returns `Ok(None)` under the same lock when `id` or any of
    /// its ancestors has been soft-deleted.
    pub fn patch_visible_node<E>(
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
        let db = self.db();
        if require_visible && is_hidden_db(&db, id)? {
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
            save_node_on(&db, &node)?;
            self.live().remove(&id);
        }
        Ok(Some(Ok(node)))
    }

    /// Remember the uuid of the last assistant message of `id`'s turn (the `--resume-session-at` point).
    pub fn set_resume_point(&self, id: NodeId, uuid: &str) -> DbResult<()> {
        self.db().execute(
            "UPDATE nodes SET last_message_uuid = ?2 WHERE id = ?1",
            params![id, uuid],
        )?;
        Ok(())
    }

    pub fn resume_point(&self, id: NodeId) -> DbResult<Option<String>> {
        Ok(self
            .db()
            .query_row(
                "SELECT last_message_uuid FROM nodes WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
    }

    /// Uses up the resume point of `id`: a session that is continued itself, not a copy of it, ends
    /// there no longer. True: there was one, and nobody else has it.
    pub fn take_resume_point(&self, id: NodeId) -> DbResult<bool> {
        let sql = "UPDATE nodes SET last_message_uuid = NULL
                   WHERE id = ?1 AND last_message_uuid IS NOT NULL";
        Ok(self.db().execute(sql, [id])? == 1)
    }

    /// The largest cumulative `total_cost_usd` any node of session `sid` recorded. A session
    /// continued by a live process, or forked from one, carries the whole session's total (spike:
    /// even past a `--resume-session-at` cut), so a turn's own cost is its total minus this.
    /// `None`: none recorded one.
    pub fn session_cost_base(&self, sid: &str) -> DbResult<Option<f64>> {
        self.db().query_row(SESSION_COST_BASE, [sid], |r| r.get(0))
    }

    pub fn get_node(&self, id: NodeId) -> DbResult<Option<Node>> {
        self.node_on(&self.db(), id).optional()
    }

    /// [`Self::get_node`] in the caller's transaction, of a node that is there.
    pub(super) fn node_on(&self, db: &Connection, id: NodeId) -> DbResult<Node> {
        let n = db
            .prepare_cached(&format!("{NODE_SELECT} WHERE id = ?1"))?
            .query_row([id], node_from_row)?;
        Ok(self.overlay(n))
    }

    /// The project's nodes minus deleted branches (a stamped node and its whole subtree) and the
    /// chats of its agents.
    /// Unordered.
    pub fn list_visible_nodes(&self, project_id: ProjectId) -> DbResult<Vec<Node>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "{GONE} {NODE_SELECT} WHERE project_id = ?1 AND agent_id IS NULL AND id NOT IN gone"
        ))?;
        stmt.query_map([project_id], node_from_row)?
            .map(|n| n.map(|n| self.overlay(n)))
            .collect()
    }

    /// [`Self::list_visible_nodes`] one at a time, in tree order: only one is in memory.
    pub fn each_visible_node(
        &self,
        project_id: ProjectId,
        mut f: impl FnMut(Node),
    ) -> DbResult<()> {
        let Snapshot { db, live } = &self.snapshot()?;
        let ids: Vec<(NodeId, Option<NodeId>)> = db
            .prepare(&format!(
                "{GONE} SELECT id, parent_id FROM nodes
                 WHERE project_id = ?1 AND agent_id IS NULL AND id NOT IN gone"
            ))?
            .query_map([project_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<DbResult<_>>()?;
        let mut read = db.prepare_cached(&format!("{NODE_SELECT} WHERE id = ?1"))?;
        for (i, _) in clerse_protocol::preorder_of(&ids) {
            f(overlaid(live, read.query_row([ids[i].0], node_from_row)?));
        }
        Ok(())
    }

    /// When the project's oldest `streaming` node outside deleted branches was made (what
    /// `project_activity` carries), or None when none streams.
    pub fn running_since(&self, project_id: ProjectId) -> DbResult<Option<i64>> {
        let db = self.db();
        // Those that ended while they could not be saved.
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

    /// `id` and everything under it, unordered.
    pub fn subtree(&self, id: NodeId) -> DbResult<Vec<Node>> {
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

    /// The newest reply of the window `id` belongs to, on its line: where a btw's plan tick shows
    /// (each branch its own plan, spec 10). `None` when there is none.
    pub fn line_tip(&self, id: NodeId) -> DbResult<Option<NodeId>> {
        let Some(head) = self.window_head(id)? else {
            return Ok(None);
        };
        for id in self.window_line_ids(head)?.into_iter().rev() {
            if (self.get_node(id)?).is_some_and(|n| n.role == Role::Assistant) {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// True when `id` or one of its ancestors is deleted.
    pub fn is_hidden(&self, id: NodeId) -> DbResult<bool> {
        is_hidden_db(&self.db(), id)
    }

    /// Deletes message `id`, every attempt at it: stamps `deleted_at`, and `deleted_seq` with the
    /// highest node id so far (the window rule orders a deletion against node creation by it);
    /// false when it already was.
    pub fn soft_delete_node(&self, id: NodeId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE nodes SET deleted_at = ?2, deleted_seq = (SELECT MAX(id) FROM nodes)
             WHERE COALESCE(resend_of, id) = (SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1)
               AND deleted_at IS NULL",
            params![id, now_ms()],
        )? > 0)
    }

    /// Undoes [`Self::soft_delete_node`]; false when message `id` was not deleted.
    pub fn restore_node(&self, id: NodeId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE nodes SET deleted_at = NULL, deleted_seq = NULL
             WHERE COALESCE(resend_of, id) = (SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1)
               AND deleted_at IS NOT NULL",
            [id],
        )? > 0)
    }

    /// Startup recovery: a node still `streaming` belongs to a turn whose process died with us.
    pub fn fail_streaming_nodes(&self) -> DbResult<usize> {
        let stuck: Vec<Node> = {
            let db = self.db();
            let mut stmt = db.prepare(&format!("{NODE_SELECT} WHERE status = 'streaming'"))?;
            stmt.query_map([], node_from_row)?
                .collect::<DbResult<_>>()?
        };
        for mut n in stuck.iter().cloned() {
            // It thought until the daemon died, some time after this: not until now.
            let last_saved =
                self.db()
                    .query_row("SELECT updated_at FROM nodes WHERE id = ?1", [n.id], |r| {
                        r.get(0)
                    })?;
            end_thinking(&mut n.content, last_saved);
            n.status = NodeStatus::Error;
            n.content.error = Some("daemon restarted mid-turn".into());
            n.content.end = Some(clerse_protocol::EndReason::DaemonRestarted);
            cancel_pending(&mut n.content); // whoever was being asked died with us

            self.save_node(&n)?;
        }
        Ok(stuck.len())
    }
}

pub(super) const NODE_SELECT: &str = "SELECT id, project_id, parent_id, role, status, content_json,
    claude_session_id, x, y, created_at, session_epoch,
    (SELECT we.session_epoch FROM window_epochs we WHERE we.window_head = nodes.id), account_id,
    resend_of, replaced, agent_id FROM nodes";

/// The deleted branches of project `?1`, with all under them.
const GONE: &str = "WITH RECURSIVE gone(id) AS (
    SELECT id FROM nodes WHERE project_id = ?1 AND deleted_at IS NOT NULL
    UNION SELECT n.id FROM nodes n JOIN gone g ON n.parent_id = g.id)";

/// A turn ended with approvals nobody answered: they become `cancelled`. Resolved at the
/// time of the call (daemon clock), never before the request.
pub fn cancel_pending(c: &mut NodeContent) {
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

/// [`Store::insert_node_as`] in the caller's transaction.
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
        content.agent_id = db
            .query_row("SELECT agent_id FROM nodes WHERE id = ?1", [beside], |r| {
                r.get(0)
            })
            .optional()?
            .flatten();
    }
    db.execute(
        "INSERT INTO nodes (project_id, parent_id, role, status, content_json, created_at, updated_at, session_epoch, account_id, resend_of, agent_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?8, ?9, ?10)",
        params![
            project_id,
            parent_id,
            enum_str(&role),
            enum_str(&status),
            to_json(&content),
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
        x: 0.0,
        y: 0.0,
        created_at: now,
    })
}

/// The open stretch of thinking, if there is one, is over since `at`.
pub fn end_thinking(c: &mut NodeContent, at: i64) {
    if let Some(open) = (c.thinking.last_mut()).filter(|t| t.finished_at.is_none()) {
        open.finished_at = Some(at.max(open.started_at));
    }
}

pub(super) fn save_node_on(db: &Connection, node: &Node) -> DbResult<()> {
    db.execute(
        "UPDATE nodes SET status = ?2, content_json = ?3, claude_session_id = ?4, updated_at = ?5,
             account_id = ?6
         WHERE id = ?1",
        params![
            node.id,
            enum_str(&node.status),
            to_json(&node.content),
            node.claude_session_id,
            now_ms(),
            node.account_id
        ],
    )?;
    Ok(())
}

/// The account of node `id`; [`FIRST_ACCOUNT`] when there is no such node.
pub(super) fn account_of(db: &Connection, id: NodeId) -> DbResult<AccountId> {
    let a = db
        .query_row("SELECT account_id FROM nodes WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(a.unwrap_or(FIRST_ACCOUNT))
}

/// The replies of project `?1` that run, oldest first. They are few: whether one is deleted is looked up
/// from it, not by a walk down from every deleted message.
const RUNNING: &str = "SELECT id, created_at FROM nodes
     WHERE project_id = ?1 AND status = 'streaming' ORDER BY created_at";

/// True when `id` or one of its ancestors is soft-deleted.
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
    // Parsed where SQLite has it: a copy of each message is what reading a chat would cost most.
    let mut content: NodeContent = serde_json::from_str(r.get_ref(5)?.as_str()?).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    })?;
    content.session_epoch = r.get::<_, i64>(10)? as u32;
    content.window_session_epoch = r.get::<_, Option<i64>>(11)?.map(|v| v as u32);
    content.resend_of = r.get(13)?;
    content.replaced = r.get(14)?;
    content.agent_id = r.get(15)?;
    Ok(Node {
        id: r.get(0)?,
        project_id: r.get(1)?,
        parent_id: r.get(2)?,
        role: enum_from_row(r, 3)?,
        status: enum_from_row(r, 4)?,
        content,
        account_id: r.get(12)?,
        claude_session_id: r.get(6)?,
        x: r.get(7)?,
        y: r.get(8)?,
        created_at: r.get(9)?,
    })
}

#[cfg(test)]
mod tests {
    use super::super::clear;
    use super::*;

    #[test]
    fn patch_node_edits_on_the_row_as_it_is_so_two_writers_keep_both_fields() {
        // Each writer used to save its own stale copy of the whole row.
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
        // A closure error writes nothing; a missing row is None.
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

    /// A big workspace that was read kept every reply from being saved.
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

    /// The `EXPLAIN QUERY PLAN` detail lines of `sql`, with `arg` bound to `?1`.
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
        // One chat: question, reply in session "s", next question.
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

        // The SQL the store runs searches `nodes` by index; none of it scans the whole table.
        // Without the index each step of a walk is a full scan (BR1: 19 s for `window_head` on
        // a 2000-node chat in a 32k-node database).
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
            // A walk scans what it has queued, one row, and no table.
            let queue = ["SCAN up", "SCAN line", "SCAN CONSTANT ROW"];
            assert!(
                (plan.iter()).all(|l| !l.starts_with("SCAN ") || queue.contains(&l.as_str())),
                "unexpected scan: {plan:?}\n{sql}"
            );
        }
    }

    /// SQLite may prepare a statement again because another value is bound to it: a walk that runs
    /// one per message then parses SQL per message.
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
