//! Persistence for `/clear` session epochs and replaced transcripts (ADR 0015).

use super::accounts::driver;
use super::attempts::attempts_on;
use super::plans::plan_shown_in;
use super::purge::{sessions_of_unanswered_branches, sessions_of_waiting_wipes};
use super::views::{bind_to_plan, cards_without_steps, count_new_items};
use super::wipe::waits_without_window;
use super::{DbResult, Store, canvas_chats, chat_of, done_on, is_hidden_db, repos, save_node_on};
use clerse_protocol::{AccountId, Driver, Node, NodeId, NodeStatus, Role, ViewId};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

mod window;
use window::{Child, continuation, forked_off, is_window_boundary, line_epoch};
#[cfg(test)]
pub(super) use window::{WINDOW_CHILDREN, WINDOW_DOWN, WINDOW_UP};
pub(super) use window::{
    line_tip, shown_in, window_epoch, window_head, window_ids, window_line_ids, window_of_session,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReplacedSession {
    pub id: i64,
    pub driver: Driver,
    pub config_dir: Option<String>,
    pub session_id: String,
    pub cwd: String,
    pub replaced_at: i64,
}

pub(crate) struct Replaced {
    pub account: AccountId,
    pub session: String,
    pub cwd: String,
}

pub(crate) struct Cleared {
    pub nodes: Vec<Node>,
    pub cards: Vec<ViewId>,
}

const REPLACE_SESSION: &str =
    "INSERT INTO replaced_sessions (session_id, cwd, replaced_at, account_id, config_dir)
     SELECT ?1, ?2, ?3, id, config_dir FROM accounts
     WHERE id = ?4 AND NOT EXISTS (
         SELECT 1 FROM wiped_sessions WHERE account_id = ?4 AND session_id = ?1)
     ON CONFLICT(account_id, session_id) DO UPDATE SET
         cwd = excluded.cwd,
         replaced_at = MAX(replaced_sessions.replaced_at, excluded.replaced_at)";

impl Store {
    pub(crate) fn clear_window(
        &self,
        head: NodeId,
        new_epoch: u32,
        sessions: &[Replaced],
        branches: &[NodeId],
        cleared_at: i64,
    ) -> DbResult<Cleared> {
        let mut written = self.view_changes();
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
        for old in sessions {
            tx.execute(
                REPLACE_SESSION,
                params![old.session, old.cwd, cleared_at, old.account],
            )?;
        }
        let plan = plan_shown_in(&tx, head)?;
        let mut nodes = vec![];
        let mut loose = vec![];
        for &branch in branches {
            let detached = self.detach_on(&tx, branch, head)?;
            loose.extend((!detached.is_empty()).then_some(branch));
            nodes.extend(detached);
        }
        let mut cards = vec![];
        if let Some(plan) = plan {
            for branch in loose {
                for card in cards_without_steps(&tx, branch)? {
                    if note_plan_at_first_wipe(&tx, card, plan)? {
                        bind_to_plan(&tx, card, plan)?;
                        cards.push(card);
                    }
                }
            }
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
            nodes.push(node);
        }
        done_on(&tx, &["chat.clear"], &[])?;
        tx.commit()?;
        count_new_items(&mut written, &cards);
        if renamed {
            self.live().remove(&head);
        }
        Ok(Cleared { nodes, cards })
    }

    pub(super) fn detach_on(
        &self,
        tx: &Connection,
        id: NodeId,
        cleared: NodeId,
    ) -> DbResult<Vec<Node>> {
        let is_hidden = is_hidden_db(tx, id)?;
        if is_hidden && !waits_without_window(tx, id)? {
            return Ok(vec![]);
        }
        let attempts = attempts_on(tx, id)?;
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
        canvas_chats::stays_beside(tx, id, left)?;
        repos::copy_on(tx, left, id)?;
        refile_started_on(tx, left)?;
        if is_hidden {
            return Ok(vec![]);
        }
        (attempts.into_iter())
            .map(|a| self.node_on(tx, a))
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn record_replaced_session(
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

    pub(crate) fn list_replaced_sessions(&self) -> DbResult<Vec<ReplacedSession>> {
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

    pub(crate) fn remove_replaced_session(&self, id: i64) -> DbResult<bool> {
        Ok(self
            .db()
            .execute("DELETE FROM replaced_sessions WHERE id = ?1", [id])?
            > 0)
    }

    /// What a next turn in any visible window could resume, a restored attempt's session, an
    /// unanswered branch's and a waiting wipe's included: these files stay (ADR 0015, 0049).
    /// The database is held meanwhile, so no message takes another session up.
    pub(crate) fn while_current_sessions_stay<T>(
        &self,
        then: impl FnOnce(&HashSet<String>) -> T,
    ) -> DbResult<T> {
        let db = self.db();
        let current = Self::window_sessions_on(&db)?;
        Ok(then(&current))
    }

    pub(crate) fn current_window_sessions(&self) -> DbResult<HashSet<String>> {
        self.while_current_sessions_stay(HashSet::clone)
    }

    fn window_sessions_on(db: &Connection) -> DbResult<HashSet<String>> {
        struct MiniNode {
            id: NodeId,
            parent_id: Option<NodeId>,
            role: Role,
            status: NodeStatus,
            session_id: Option<String>,
            session_epoch: u32,
            message: NodeId,
            replaced: bool,
        }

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
        let deleted: Vec<(NodeId, Child)> = {
            let mut stmt = db.prepare(
                "SELECT id, parent_id, deleted_seq, role = 'user', status = 'draft' FROM nodes
                 WHERE deleted_at IS NOT NULL AND parent_id IS NOT NULL AND resend_of IS NULL",
            )?;
            stmt.query_map([], |r| {
                let child = Child {
                    id: r.get(0)?,
                    deleted_seq: Some(r.get(2)?),
                    candidate: false,
                    user: r.get(3)?,
                    draft: r.get(4)?,
                };
                Ok((r.get(1)?, child))
            })?
            .collect::<DbResult<_>>()?
        };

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

        let mut cleared_epochs: HashMap<NodeId, u32> = HashMap::new();
        {
            let mut stmt = db.prepare("SELECT window_head, session_epoch FROM window_epochs")?;
            for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
                let (h, e) = row?;
                cleared_epochs.insert(h, e as u32);
            }
        }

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
        let continuation_of = |id: NodeId| continuation(kids_of(id));

        let mut active = sessions_of_waiting_wipes(db)?;
        active.extend(sessions_of_unanswered_branches(db)?);
        for head in rows.iter().filter(|n| n.message == n.id) {
            let marked = marked_heads.contains(&head.id);
            let forked = match head.parent_id {
                Some(p) if !marked && head.role == Role::User => forked_off(kids_of(p), head.id),
                _ => false,
            };
            if !is_window_boundary(head.parent_id, marked, forked) {
                continue;
            }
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
                active.insert(sid.clone());
            }
        }
        Ok(active)
    }
}

pub(super) fn note_plan_at_first_wipe(
    db: &Connection,
    card: ViewId,
    plan: NodeId,
) -> DbResult<bool> {
    let first_wipe = "UPDATE wipe_cards SET pinned_to = ?2
        WHERE view_id = ?1 AND wipe_id = (
            SELECT min(wipe_id) FROM wipe_cards WHERE view_id = ?1 AND node_id IS NOT NULL)";
    Ok(db.execute(first_wipe, [card, plan])? > 0)
}

pub(super) fn refile_started_on(db: &Connection, chat: NodeId) -> DbResult<()> {
    for table in ["agents", "shells"] {
        let replies: Vec<NodeId> = db
            .prepare(&format!(
                "SELECT DISTINCT parent_node_id FROM {table} WHERE chat_id = ?1"
            ))?
            .query_map([chat], |r| r.get(0))?
            .collect::<DbResult<_>>()?;
        for reply in replies {
            let now = chat_of(db, reply)?;
            if now != chat {
                db.execute(
                    &format!("UPDATE {table} SET chat_id = ?1 WHERE parent_node_id = ?2"),
                    [now, reply],
                )?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
