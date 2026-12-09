//! Persistence for `/clear` session epochs and replaced transcripts (migration 0021, ADR 0015).

use super::{DbResult, Store};
use clerse_protocol::{Node, NodeId, NodeStatus, Role};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Single source of truth for whether a visible child node can continue its parent's window.
/// A `resend_of` sibling or an explicitly marked branch/fork head (`window:<id>/permission_mode`)
/// starts its own window instead.
#[inline]
pub(crate) fn is_continuation_candidate(is_resend: bool, is_marked_head: bool) -> bool {
    !is_resend && !is_marked_head
}

/// Single source of truth for whether a node starts a new window (boundary):
/// 1. a root node (`parent_id.is_none()`),
/// 2. a retry / edit sibling (`is_resend`),
/// 3. a node explicitly marked as a branch/fork head (`is_marked_head`), or
/// 4. a user node whose parent already has an earlier visible continuation (`first_continuation < id`).
#[inline]
pub(crate) fn is_window_boundary(
    id: NodeId,
    parent_id: Option<NodeId>,
    role: Role,
    is_resend: bool,
    is_marked_head: bool,
    first_continuation: Option<NodeId>,
) -> bool {
    parent_id.is_none()
        || is_resend
        || is_marked_head
        || (role == Role::User
            && parent_id.is_some()
            && first_continuation.is_some_and(|first| first < id))
}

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
    /// True when `id` is explicitly marked as a branch/fork window head via
    /// `window:<id>/permission_mode` (ADR 0013).
    pub fn is_marked_window_head(&self, id: NodeId) -> DbResult<bool> {
        Ok(self
            .get_setting(&format!("window:{id}"), "permission_mode")?
            .is_some())
    }

    /// Lowest-id visible child of `parent_id` that continues `parent_id`'s own window (neither a
    /// `resend_of` sibling nor an explicitly marked branch/fork head).
    pub fn window_continuation_child(&self, parent_id: NodeId) -> DbResult<Option<Node>> {
        for child in self.visible_children(parent_id)? {
            if is_continuation_candidate(
                child.content.resend_of.is_some(),
                self.is_marked_window_head(child.id)?,
            ) {
                return Ok(Some(child));
            }
        }
        Ok(None)
    }

    /// Head node of the chat or branch window `node_id` belongs to, or `None` if `node_id` does
    /// not exist. Walks up from `node_id` and stops at the nearest [`is_window_boundary`].
    ///
    /// Crucially does NOT follow `resend_of` to the original chat root: a retry/edit sibling
    /// starts its own window in `Ask` and never inherits the original window's `Auto`/`Bypass`.
    pub fn window_head(&self, node_id: NodeId) -> DbResult<Option<NodeId>> {
        let Some(node) = self.get_node(node_id)? else {
            return Ok(None);
        };
        let mut chain = self.ancestors(node.id)?;
        chain.push(node);
        for n in chain.iter().rev() {
            let is_resend = n.content.resend_of.is_some();
            let is_marked = self.is_marked_window_head(n.id)?;
            let first_cont = if !is_resend && !is_marked && n.role == Role::User {
                match n.parent_id {
                    Some(p) => self.window_continuation_child(p)?.map(|c| c.id),
                    None => None,
                }
            } else {
                None
            };
            if is_window_boundary(n.id, n.parent_id, n.role, is_resend, is_marked, first_cont) {
                return Ok(Some(n.id));
            }
        }
        Ok(Some(chain[0].id))
    }

    /// Walk down window `head`'s own continuation line (the exact inverse of
    /// [`Store::window_head`]): starts at `head` and follows [`Store::window_continuation_child`].
    pub fn window_line(&self, head: NodeId) -> DbResult<Vec<Node>> {
        let mut line = Vec::new();
        let Some(mut cur) = self.get_node(head)? else {
            return Ok(line);
        };
        loop {
            let cur_id = cur.id;
            line.push(cur);
            match self.window_continuation_child(cur_id)? {
                Some(n) => cur = n,
                None => break,
            }
        }
        Ok(line)
    }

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

    /// Record a single replaced session row (used by tests).
    #[cfg(test)]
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

        // First continuation child of each node (uses the single shared window-boundary rule):
        // the lowest-id visible child that is neither a resend nor an explicitly marked head.
        let continuation_of = |id: NodeId| -> Option<NodeId> {
            children.get(&id)?.iter().copied().find(|&cid| {
                let c = by_id[&cid];
                is_continuation_candidate(c.is_resend, marked_heads.contains(&cid))
            })
        };

        // Every window head via the single shared `is_window_boundary` rule.
        let mut heads = Vec::new();
        for n in &rows {
            let first_cont = n.parent_id.and_then(continuation_of);
            if is_window_boundary(
                n.id,
                n.parent_id,
                n.role,
                n.is_resend,
                marked_heads.contains(&n.id),
                first_cont,
            ) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::NodeContent;
    use serde_json::json;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() as usize) % n
        }
        fn chance(&mut self, num: u64, den: u64) -> bool {
            (self.next() % den) < num
        }
    }

    #[test]
    fn window_boundary_functions_agree_on_random_dags() {
        let mut rng = Rng(0x5EED_CAFE_B1F1_0001);
        for trial in 0..60u64 {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(&dir.path().join("clerse.db")).unwrap();
            let proj = store.add_project("/tmp/rand-dag", "demo").unwrap();

            // Track nodes by role so we generate realistic Clerse DAG shapes (roots are User;
            // User -> Assistant with at most 1 continuation; Assistant -> User with forks,
            // resends, marked heads, drafts, clears, and soft-deleted subtrees).
            let mut users: Vec<NodeId> = Vec::new();
            let mut assistants: Vec<NodeId> = Vec::new();
            let mut user_has_asst: HashSet<NodeId> = HashSet::new();
            let mut sid_counter = 0u64;

            let n_steps = 10 + rng.below(25);
            for _ in 0..n_steps {
                let make_root = users.is_empty() || rng.chance(1, 7);
                if make_root {
                    let is_resend = !users.is_empty() && rng.chance(1, 4);
                    let resend_of = if is_resend {
                        Some(users[rng.below(users.len())])
                    } else {
                        None
                    };
                    let status = if rng.chance(1, 5) {
                        NodeStatus::Draft
                    } else {
                        NodeStatus::Done
                    };
                    let n = store
                        .insert_node(
                            proj.id,
                            None,
                            Role::User,
                            status,
                            NodeContent {
                                resend_of,
                                ..Default::default()
                            },
                        )
                        .unwrap();
                    users.push(n.id);
                    continue;
                }

                // Either add an assistant reply to a Done user without one, or add a User child
                // under an Assistant (continuation, fork, resend, or marked branch).
                let open_users: Vec<NodeId> = users
                    .iter()
                    .copied()
                    .filter(|u| {
                        !user_has_asst.contains(u)
                            && store
                                .get_node(*u)
                                .unwrap()
                                .is_some_and(|n| n.status == NodeStatus::Done)
                    })
                    .collect();

                if !open_users.is_empty() && (assistants.is_empty() || rng.chance(1, 2)) {
                    let uid = open_users[rng.below(open_users.len())];
                    let parent_epoch = store.get_node(uid).unwrap().unwrap().content.session_epoch;
                    let mut a = store
                        .insert_node(
                            proj.id,
                            Some(uid),
                            Role::Assistant,
                            NodeStatus::Done,
                            NodeContent {
                                session_epoch: parent_epoch,
                                ..Default::default()
                            },
                        )
                        .unwrap();
                    if rng.chance(3, 4) {
                        sid_counter += 1;
                        a.claude_session_id = Some(format!("sess-{trial}-{sid_counter}"));
                        store.save_node(&a).unwrap();
                    }
                    user_has_asst.insert(uid);
                    assistants.push(a.id);
                } else if !assistants.is_empty() {
                    let aid = assistants[rng.below(assistants.len())];
                    let parent_node = store.get_node(aid).unwrap().unwrap();
                    let is_resend = rng.chance(1, 5);
                    let resend_of = if is_resend {
                        Some(users[rng.below(users.len())])
                    } else {
                        None
                    };
                    let status = if rng.chance(1, 5) {
                        NodeStatus::Draft
                    } else {
                        NodeStatus::Done
                    };
                    let head = store.window_head(aid).unwrap().unwrap();
                    let epoch = if is_resend {
                        parent_node.content.session_epoch
                    } else {
                        store.window_epoch(head).unwrap()
                    };
                    let u = store
                        .insert_node(
                            proj.id,
                            Some(aid),
                            Role::User,
                            status,
                            NodeContent {
                                resend_of,
                                session_epoch: epoch,
                                ..Default::default()
                            },
                        )
                        .unwrap();
                    if !is_resend && rng.chance(1, 3) {
                        store
                            .set_setting(
                                &format!("window:{}", u.id),
                                "permission_mode",
                                &json!("ask"),
                            )
                            .unwrap();
                    }
                    users.push(u.id);
                }

                // Randomly clear a window.
                if !users.is_empty() && rng.chance(1, 8) {
                    let pick = users[rng.below(users.len())];
                    if !store.is_hidden(pick).unwrap() {
                        let head = store.window_head(pick).unwrap().unwrap();
                        let next_epoch = store.window_epoch(head).unwrap() + 1;
                        store
                            .clear_window(head, next_epoch, "/tmp/rand-dag", &[], 1_000)
                            .unwrap();
                    }
                }

                // Randomly soft-delete a non-root node.
                if users.len() > 2 && rng.chance(1, 10) {
                    let pick = users[rng.below(users.len())];
                    if let Some(n) = store.get_node(pick).unwrap()
                        && n.parent_id.is_some()
                    {
                        store.soft_delete_node(pick).unwrap();
                    }
                }
            }

            // Now verify all three window-boundary functions agree completely on every visible node.
            let visible = store.list_visible_nodes(proj.id).unwrap();
            let mut heads: HashSet<NodeId> = HashSet::new();
            for n in &visible {
                let h = store.window_head(n.id).unwrap().unwrap();
                heads.insert(h);
                let line = store.window_line(h).unwrap();
                assert_eq!(
                    line.first().map(|x| x.id),
                    Some(h),
                    "trial {trial}: window_line({h}) must start with {h}"
                );
                assert!(
                    line.iter().any(|x| x.id == n.id),
                    "trial {trial}: visible node {} has window_head {h} but is missing from window_line({h}): {:?}",
                    n.id,
                    line.iter().map(|x| x.id).collect::<Vec<_>>()
                );
            }

            // Compute expected protected sessions directly from `window_head` + `window_line`.
            let mut expected_sessions: HashSet<String> = HashSet::new();
            for &h in &heads {
                let line = store.window_line(h).unwrap();
                for x in &line {
                    assert_eq!(
                        store.window_head(x.id).unwrap(),
                        Some(h),
                        "trial {trial}: node {} in window_line({h}) must resolve back to {h}",
                        x.id
                    );
                }
                let cur_epoch = store.window_epoch(h).unwrap();
                let latest_sid = line
                    .iter()
                    .filter(|x| x.content.session_epoch == cur_epoch)
                    .filter_map(|x| x.claude_session_id.as_deref())
                    .next_back();
                if let Some(sid) = latest_sid {
                    expected_sessions.insert(sid.to_owned());
                } else {
                    let head_node = &line[0];
                    if head_node.status == NodeStatus::Draft
                        && let Some(pid) = head_node.parent_id
                        && let Some(parent) = store.get_node(pid).unwrap()
                        && !store.is_hidden(pid).unwrap()
                        && parent.content.session_epoch == cur_epoch
                        && let Some(sid) = parent.claude_session_id.as_deref()
                    {
                        expected_sessions.insert(sid.to_owned());
                    }
                }
            }

            let actual_sessions = store.current_window_sessions().unwrap();
            assert_eq!(
                actual_sessions, expected_sessions,
                "trial {trial}: current_window_sessions diverged from window_head + window_line"
            );
        }
    }
}
