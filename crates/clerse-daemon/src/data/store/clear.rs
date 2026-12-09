#![cfg_attr(not(test), allow(dead_code))]
//! Persistence for `/clear` session epochs and replaced transcripts (migration 0021, ADR 0015).

use super::{DbResult, Store};
use clerse_protocol::{NodeId, NodeStatus, Role};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// A CLI session replaced by `chat.clear` and scheduled for transcript deletion after the 7-day
/// retention window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplacedSession {
    pub id: i64,
    pub session_id: String,
    pub cwd: String,
    /// Unix milliseconds, UTC, when the session was replaced.
    pub replaced_at: i64,
}

impl Store {
    /// Current `session_epoch` for window `head`: the greater of `window_epochs.session_epoch`
    /// (if cleared at least once) and `head`'s own `nodes.session_epoch` (a branch inherits its
    /// parent's epoch until cleared).
    pub fn window_epoch(&self, head: NodeId) -> DbResult<u32> {
        let db = self.db();
        let node_epoch: u32 = db
            .query_row(
                "SELECT session_epoch FROM nodes WHERE id = ?1",
                [head],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0) as u32;
        let cleared_epoch: u32 = db
            .query_row(
                "SELECT session_epoch FROM window_epochs WHERE window_head = ?1",
                [head],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0) as u32;
        Ok(node_epoch.max(cleared_epoch))
    }

    /// Record a `/clear` on window `head`: bump its `window_epochs.session_epoch` to `new_epoch`
    /// and record every replaced `session_id` (with `cwd` and `cleared_at`) for the retention
    /// sweep, all in one transaction.
    pub fn clear_window(
        &self,
        head: NodeId,
        new_epoch: u32,
        cwd: &str,
        session_ids: &[String],
        cleared_at: i64,
    ) -> DbResult<()> {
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
        for sid in session_ids {
            tx.execute(
                "INSERT INTO replaced_sessions (session_id, cwd, replaced_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(session_id) DO UPDATE SET
                     cwd = excluded.cwd,
                     replaced_at = MAX(replaced_sessions.replaced_at, excluded.replaced_at)",
                params![sid, cwd, cleared_at],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Record a single replaced session row (used by tests and maintenance helpers).
    pub fn record_replaced_session(
        &self,
        session_id: &str,
        cwd: &str,
        replaced_at: i64,
    ) -> DbResult<i64> {
        let db = self.db();
        db.execute(
            "INSERT INTO replaced_sessions (session_id, cwd, replaced_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(session_id) DO UPDATE SET
                 cwd = excluded.cwd,
                 replaced_at = MAX(replaced_sessions.replaced_at, excluded.replaced_at)",
            params![session_id, cwd, replaced_at],
        )?;
        db.query_row(
            "SELECT id FROM replaced_sessions WHERE session_id = ?1",
            [session_id],
            |r| r.get(0),
        )
    }

    /// All pending `replaced_sessions` rows, oldest first.
    pub fn list_replaced_sessions(&self) -> DbResult<Vec<ReplacedSession>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT id, session_id, cwd, replaced_at
             FROM replaced_sessions
             ORDER BY replaced_at ASC, id ASC",
        )?;
        stmt.query_map([], |r| {
            Ok(ReplacedSession {
                id: r.get(0)?,
                session_id: r.get(1)?,
                cwd: r.get(2)?,
                replaced_at: r.get(3)?,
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

    /// Every `claude_session_id` that is currently the active session of ANY visible window
    /// across all projects (including archived projects and Draft branches waiting to resume
    /// their parent's session). The transcript sweep cross-checks this set before unlinking so it
    /// can never delete the current session of any window.
    pub fn current_window_sessions(&self) -> DbResult<HashSet<String>> {
        struct MiniNode {
            id: NodeId,
            parent_id: Option<NodeId>,
            role: Role,
            status: NodeStatus,
            session_id: Option<String>,
            session_epoch: u32,
            is_resend: bool,
        }

        let db = self.db();
        // Load every visible node (neither deleted itself nor under a deleted ancestor).
        let mut stmt = db.prepare(
            "WITH RECURSIVE gone(id) AS (
                 SELECT id FROM nodes WHERE deleted_at IS NOT NULL
                 UNION SELECT n.id FROM nodes n JOIN gone g ON n.parent_id = g.id
             )
             SELECT id, parent_id, role, status, claude_session_id, session_epoch,
                    json_extract(content_json, '$.resend_of') IS NOT NULL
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
                    is_resend: r.get(6)?,
                })
            })?
            .collect::<DbResult<_>>()?;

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

        // Index nodes by id and build ordered visible children lists.
        let by_id: HashMap<NodeId, &MiniNode> = rows.iter().map(|n| (n.id, n)).collect();
        let mut children: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for n in &rows {
            if let Some(pid) = n.parent_id {
                children.entry(pid).or_default().push(n.id);
            }
        }

        // First continuation child of each node (mirrors `mode::window_head` / `has_continuation`):
        // the lowest-id visible child that is neither a resend nor an explicitly marked head.
        let continuation_of = |id: NodeId| -> Option<NodeId> {
            children.get(&id)?.iter().copied().find(|&cid| {
                let c = by_id[&cid];
                !c.is_resend && !marked_heads.contains(&cid)
            })
        };

        // Every window head is either a root, a resend, a marked head, or a user child that is NOT
        // its parent's first continuation (a direct fork).
        let mut heads = Vec::new();
        for n in &rows {
            let is_head = n.parent_id.is_none()
                || n.is_resend
                || marked_heads.contains(&n.id)
                || (n.role == Role::User
                    && n.parent_id
                        .is_some_and(|p| continuation_of(p) != Some(n.id)));
            if is_head {
                heads.push(n.id);
            }
        }

        let mut active = HashSet::new();
        for head in heads {
            let head_node = by_id[&head];
            let cur_epoch = cleared_epochs
                .get(&head)
                .copied()
                .unwrap_or(0)
                .max(head_node.session_epoch);

            // Walk down this window's own continuation line and find its latest session in
            // `cur_epoch`.
            let mut latest_sid: Option<&str> = None;
            let mut cur = Some(head);
            while let Some(id) = cur {
                let n = by_id[&id];
                if n.session_epoch == cur_epoch
                    && let Some(sid) = n.session_id.as_deref()
                {
                    latest_sid = Some(sid);
                }
                cur = continuation_of(id);
            }
            if let Some(sid) = latest_sid {
                active.insert(sid.to_owned());
            } else if head_node.status == NodeStatus::Draft
                && let Some(pid) = head_node.parent_id
                && let Some(parent) = by_id.get(&pid)
                && parent.session_epoch == cur_epoch
                && let Some(sid) = parent.session_id.as_deref()
            {
                // Unsent draft branch waiting to resume its parent's session.
                active.insert(sid.to_owned());
            }
        }
        Ok(active)
    }
}
