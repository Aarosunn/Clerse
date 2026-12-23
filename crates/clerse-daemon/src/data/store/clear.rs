//! Persistence for `/clear` session epochs and replaced transcripts (ADR 0015).

use super::accounts::driver;
use super::attempts::ATTEMPTS;
use super::{DbResult, Store, chat_of, is_hidden_db, save_node_on};
use clerse_protocol::{AccountId, Driver, Node, NodeId, NodeStatus, Role};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

mod window;
use window::{Child, continuation, forked_off, is_window_boundary, line_epoch};
#[cfg(test)]
pub(super) use window::{WINDOW_CHILDREN, WINDOW_DOWN, WINDOW_UP};

/// A CLI session replaced by `chat.clear` and scheduled for transcript deletion after the 7-day
/// retention window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplacedSession {
    pub id: i64,
    /// Whose session it is.
    pub driver: Driver,
    /// The settings folder its account had then; `None`: the CLI's default one.
    pub config_dir: Option<String>,
    pub session_id: String,
    pub cwd: String,
    /// Unix milliseconds, UTC, when the session was replaced.
    pub replaced_at: i64,
}

/// Schedules session `?1` of account `?4` for deletion, with the folder the account has now: it can
/// get another one before the time is up, and the transcript stays where it is.
const REPLACE_SESSION: &str =
    "INSERT INTO replaced_sessions (session_id, cwd, replaced_at, account_id, config_dir)
     VALUES (?1, ?2, ?3, ?4, (SELECT config_dir FROM accounts WHERE id = ?4))
     ON CONFLICT(account_id, session_id) DO UPDATE SET
         cwd = excluded.cwd,
         replaced_at = MAX(replaced_sessions.replaced_at, excluded.replaced_at)";

impl Store {
    /// A `/clear` of window `head`, whole or not at all: its `window_epochs.session_epoch` becomes
    /// `new_epoch`, every replaced session (account, session id; with `cwd` and `cleared_at`) is
    /// noted for the retention sweep, `branches` become chats ([`Self::detach_on`]), and `head`
    /// loses its title and description ("New chat"; the next message gives it one again). Returns
    /// the nodes that changed.
    pub fn clear_window(
        &self,
        head: NodeId,
        new_epoch: u32,
        cwd: &str,
        sessions: &[(AccountId, String)],
        branches: &[NodeId],
        cleared_at: i64,
    ) -> DbResult<Vec<Node>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(
            "INSERT INTO window_epochs (window_head, session_epoch, cleared_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(window_head) DO UPDATE SET
                 session_epoch = excluded.session_epoch,
                 cleared_at = excluded.cleared_at",
            params![head, new_epoch as i64, cleared_at],
        )?;
        for (account, sid) in sessions {
            tx.execute(REPLACE_SESSION, params![sid, cwd, cleared_at, account])?;
        }
        let mut changed = vec![];
        for &branch in branches {
            changed.extend(self.detach_on(&tx, branch, head)?);
        }
        let mut node = self.node_on(&tx, head)?;
        let before = node.content.clone();
        node.content.title = None;
        node.content.title_by = None;
        node.content.tab_named = false;
        node.content.description = None;
        node.content.described_by = None;
        let renamed = node.content != before;
        if renamed {
            save_node_on(&tx, &node)?;
            changed.push(node);
        }
        tx.commit()?;
        if renamed {
            self.live().remove(&head);
        }
        Ok(changed)
    }

    /// Detach the visible branch whose head is `id` into its own root chat (`parent_id = NULL`,
    /// every attempt at its first message; [`Store::context`] still finds what was above it), with
    /// `content.detached_from = cleared`, the head of the window that was cleared. A docked one had
    /// no window and gets none: it becomes a closed chat (`off_canvas`). Returns the nodes that
    /// changed, none if `id` is deleted.
    fn detach_on(&self, tx: &Connection, id: NodeId, cleared: NodeId) -> DbResult<Vec<Node>> {
        if is_hidden_db(tx, id)? {
            return Ok(vec![]);
        }
        let attempts: Vec<NodeId> = (tx.prepare_cached(ATTEMPTS)?)
            .query_map([id], |r| r.get(0))?
            .collect::<DbResult<_>>()?;
        let left = chat_of(tx, id)?;
        tx.execute(
            "UPDATE nodes SET made_from = parent_id WHERE id = ?1 AND parent_id IS NOT NULL",
            [id],
        )?;
        for &a in &attempts {
            tx.execute("UPDATE nodes SET parent_id = NULL WHERE id = ?1", [a])?;
        }
        tx.execute(
            "UPDATE nodes SET content_json =
                 json_set(json_remove(content_json, '$.docked'),
                     '$.detached_from', ?2,
                     '$.off_canvas',
                     json(iif(json_extract(content_json, '$.docked'), 'true', 'false')))
             WHERE id = ?1",
            [id, cleared],
        )?;
        // What its replies started goes with it, those of the branches made in it too: `chat_id`
        // names the chat they are in now.
        for table in ["agents", "shells"] {
            let replies: Vec<NodeId> = tx
                .prepare(&format!(
                    "SELECT DISTINCT parent_node_id FROM {table} WHERE chat_id = ?1"
                ))?
                .query_map([left], |r| r.get(0))?
                .collect::<DbResult<_>>()?;
            for reply in replies {
                if chat_of(tx, reply)? == id {
                    tx.execute(
                        &format!("UPDATE {table} SET chat_id = ?1 WHERE parent_node_id = ?2"),
                        [id, reply],
                    )?;
                }
            }
        }
        (attempts.into_iter())
            .map(|a| self.node_on(tx, a))
            .collect()
    }

    /// Record a single replaced session row (used by tests).
    #[cfg(test)]
    pub fn record_replaced_session(
        &self,
        account: AccountId,
        session_id: &str,
        cwd: &str,
        replaced_at: i64,
    ) -> DbResult<i64> {
        let db = self.db();
        db.execute(
            REPLACE_SESSION,
            params![session_id, cwd, replaced_at, account],
        )?;
        db.query_row(
            "SELECT id FROM replaced_sessions WHERE session_id = ?1 AND account_id = ?2",
            params![session_id, account],
            |r| r.get(0),
        )
    }

    /// All pending `replaced_sessions` rows, oldest first.
    pub fn list_replaced_sessions(&self) -> DbResult<Vec<ReplacedSession>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT s.id, s.session_id, s.cwd, s.replaced_at, s.config_dir, a.driver
             FROM replaced_sessions s JOIN accounts a ON a.id = s.account_id
             ORDER BY s.replaced_at ASC, s.id ASC",
        )?;
        stmt.query_map([], |r| {
            Ok(ReplacedSession {
                id: r.get(0)?,
                session_id: r.get(1)?,
                cwd: r.get(2)?,
                replaced_at: r.get(3)?,
                config_dir: r.get(4)?,
                driver: driver(r, 5)?,
            })
        })?
        .collect()
    }

    /// Remove a handled `replaced_sessions` row (deleted on disk, or already gone).
    pub fn remove_replaced_session(&self, id: i64) -> DbResult<bool> {
        Ok(self
            .db()
            .execute("DELETE FROM replaced_sessions WHERE id = ?1", [id])?
            > 0)
    }

    /// Every `claude_session_id` in the current epoch of ANY visible window across all projects
    /// (including archived projects and Draft branches waiting to resume their parent's session):
    /// what a next turn could resume, on the window's line or after `turn.restore` of a replaced
    /// attempt. The transcript sweep cross-checks this set before unlinking so it can never
    /// delete a session a window still needs.
    pub fn current_window_sessions(&self) -> DbResult<HashSet<String>> {
        struct MiniNode {
            id: NodeId,
            parent_id: Option<NodeId>,
            role: Role,
            status: NodeStatus,
            session_id: Option<String>,
            session_epoch: u32,
            /// The message it is an attempt at, by the first one.
            message: NodeId,
            replaced: bool,
        }

        let db = self.db();
        // Load every visible node (neither deleted itself nor under a deleted ancestor).
        let mut stmt = db.prepare(
            "WITH RECURSIVE gone(id) AS (
                 SELECT id FROM nodes WHERE deleted_at IS NOT NULL
                 UNION SELECT n.id FROM nodes n JOIN gone g ON n.parent_id = g.id
             )
             SELECT id, parent_id, role, status, claude_session_id, session_epoch,
                    COALESCE(resend_of, id), replaced
             FROM nodes
             WHERE id NOT IN gone
             ORDER BY id ASC",
        )?;
        let rows: Vec<MiniNode> = stmt
            .query_map([], |r| {
                let role_s: String = r.get(2)?;
                let status_s: String = r.get(3)?;
                let role: Role = serde_json::from_value(Value::String(role_s)).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        2,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?;
                let status: NodeStatus =
                    serde_json::from_value(Value::String(status_s)).map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(
                            3,
                            rusqlite::types::Type::Text,
                            Box::new(e),
                        )
                    })?;
                Ok(MiniNode {
                    id: r.get(0)?,
                    parent_id: r.get(1)?,
                    role,
                    status,
                    session_id: r.get(4)?,
                    session_epoch: r.get::<_, i64>(5)? as u32,
                    message: r.get(6)?,
                    replaced: r.get(7)?,
                })
            })?
            .collect::<DbResult<_>>()?;
        // Directly deleted nodes, for the window rule's view of their (visible) parents' children.
        let deleted: Vec<(NodeId, Child)> = {
            let mut stmt = db.prepare(
                "SELECT id, parent_id, deleted_seq, role = 'user', status = 'draft' FROM nodes
                 WHERE deleted_at IS NOT NULL AND parent_id IS NOT NULL AND resend_of IS NULL",
            )?;
            stmt.query_map([], |r| {
                let child = Child {
                    id: r.get(0)?,
                    deleted_seq: Some(r.get(2)?),
                    candidate: false, // set below, once the marks are read
                    user: r.get(3)?,
                    draft: r.get(4)?,
                };
                Ok((r.get(1)?, child))
            })?
            .collect::<DbResult<_>>()?
        };

        // Explicitly marked window heads (`window:<id>/permission_mode`, ADR 0013).
        let mut marked_heads: HashSet<NodeId> = HashSet::new();
        {
            let mut stmt = db.prepare(
                "SELECT scope FROM settings
                 WHERE scope LIKE 'window:%' AND key = 'permission_mode'",
            )?;
            for scope in stmt.query_map([], |r| r.get::<_, String>(0))? {
                if let Some(id) = scope?.strip_prefix("window:").and_then(|s| s.parse().ok()) {
                    marked_heads.insert(id);
                }
            }
        }

        // Stored window clear epochs.
        let mut cleared_epochs: HashMap<NodeId, u32> = HashMap::new();
        {
            let mut stmt = db.prepare("SELECT window_head, session_epoch FROM window_epochs")?;
            for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
                let (h, e) = row?;
                cleared_epochs.insert(h, e as u32);
            }
        }

        // What an unsent branch goes on from, by the branch: the reply above it, or the one that was
        // there before a `/clear` (then in another chat, which may be deleted).
        let mut goes_on_from: HashMap<NodeId, (u32, String)> = HashMap::new();
        {
            let mut stmt = db.prepare(
                "SELECT d.id, p.session_epoch, p.claude_session_id
                 FROM nodes d JOIN nodes p ON p.id = COALESCE(d.parent_id, d.made_from)
                 WHERE d.status = 'draft' AND p.claude_session_id IS NOT NULL",
            )?;
            for row in stmt.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))? {
                let (draft, from) = row?;
                goes_on_from.insert(draft, from);
            }
        }

        // Index messages by their attempts, and build each node's children as the window rule sees
        // them (visible and directly deleted, by id).
        let mut attempts: HashMap<NodeId, Vec<&MiniNode>> = HashMap::new();
        for n in &rows {
            attempts.entry(n.message).or_default().push(n);
        }
        let mut children: HashMap<NodeId, Vec<Child>> = HashMap::new();
        for n in rows.iter().filter(|n| n.message == n.id) {
            if let Some(pid) = n.parent_id {
                children.entry(pid).or_default().push(Child {
                    id: n.id,
                    deleted_seq: None,
                    candidate: !marked_heads.contains(&n.id),
                    user: n.role == Role::User,
                    draft: n.status == NodeStatus::Draft,
                });
            }
        }
        for (pid, child) in deleted {
            children.entry(pid).or_default().push(Child {
                candidate: !marked_heads.contains(&child.id),
                ..child
            });
        }
        for kids in children.values_mut() {
            kids.sort_by_key(|c| c.id);
        }
        let kids_of = |id: NodeId| children.get(&id).map_or(&[][..], Vec::as_slice);
        // The message continuing each node's window (the single shared `continuation` rule).
        let continuation_of = |id: NodeId| continuation(kids_of(id));

        let mut active = HashSet::new();
        // Every window head via the single shared `is_window_boundary` rule.
        for head in rows.iter().filter(|n| n.message == n.id) {
            let marked = marked_heads.contains(&head.id);
            let forked = match head.parent_id {
                Some(p) if !marked && head.role == Role::User => forked_off(kids_of(p), head.id),
                _ => false,
            };
            if !is_window_boundary(head.parent_id, marked, forked) {
                continue;
            }
            // Down the window's line first: its epoch depends on the last node ([`line_epoch`],
            // the rule `window_epoch` uses).
            let standing = |m: NodeId| {
                (attempts.get(&m).into_iter().flatten())
                    .find(|n| !n.replaced)
                    .copied()
            };
            let mut cur = standing(head.id);
            let first = cur.map_or(head.session_epoch, |n| n.session_epoch);
            let mut last = first;
            while let Some(n) = cur {
                last = n.session_epoch;
                cur = continuation_of(n.id).and_then(standing);
            }
            let cleared = cleared_epochs.get(&head.id).copied();
            let cur_epoch = line_epoch(cleared, first, last);

            // Then down every line through its attempts: a turn at its end resumes the last
            // session of that epoch on it.
            let mut found = false;
            let mut messages: Vec<(NodeId, Option<&String>)> = vec![(head.id, None)];
            while let Some((m, above)) = messages.pop() {
                for n in attempts.get(&m).into_iter().flatten() {
                    let own = n.session_id.as_ref();
                    let sid = own.filter(|_| n.session_epoch == cur_epoch).or(above);
                    match (continuation_of(n.id), sid) {
                        (Some(next), _) => messages.push((next, sid)),
                        (None, Some(sid)) => {
                            found = true;
                            active.insert(sid.clone());
                        }
                        (None, None) => {}
                    }
                }
            }
            if !found
                && head.status == NodeStatus::Draft
                && let Some((epoch, sid)) = goes_on_from.get(&head.id)
                && *epoch == cur_epoch
            {
                // Unsent draft branch waiting to resume that session.
                active.insert(sid.clone());
            }
        }
        Ok(active)
    }
}

#[cfg(test)]
mod tests;
