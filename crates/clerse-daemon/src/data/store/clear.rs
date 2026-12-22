//! Persistence for `/clear` session epochs and replaced transcripts (ADR 0015).

use super::accounts::driver;
use super::attempts::ATTEMPTS;
use super::{DbResult, Store, chat_of, is_hidden_db, save_node_on};
use clerse_protocol::{AccountId, Driver, Node, NodeId, NodeStatus, Role};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// One child message of a node as the window rule sees it, deleted ones included. The attempts at
/// one message (ADR 0024) are one child, by the first attempt's id: which of them stands changes
/// what a window's line goes through, never which window it is.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Child {
    pub id: NodeId,
    /// `nodes.deleted_seq`: the highest node id when it was soft-deleted (every node with an id
    /// up to it was made before the deletion); `None` while visible.
    pub deleted_seq: Option<NodeId>,
    /// It can continue its parent's window: it is not marked as the head of one of its own
    /// (`window:<id>/permission_mode`).
    pub candidate: bool,
    /// A user message (rule 3 applies to those only).
    pub user: bool,
    /// An unsent draft: it ranks after every sent message, as in the UI (`derive/windows.rs`).
    pub draft: bool,
}

/// Rule 3 (see [`is_window_boundary`]): the candidate child `id` forked off its parent's window
/// because an older candidate sibling existed when it was made (visible, or deleted after `id`
/// was made). Deleted siblings count so that a fork made before C23d (which has no `window:<id>`
/// mark) stays a window of its own after the continuation it forked beside is deleted, while a
/// message sent after that deletion continues the window. Creation and deletion are ordered by
/// node id (`deleted_seq`), never by the wall clock, so a clock step or a shared millisecond
/// cannot reorder them. An unsent draft ranks after every sent message: it makes none of them
/// a fork, and is one itself beside any visible sent candidate, older or newer.
pub(crate) fn forked_off(siblings: &[Child], id: NodeId) -> bool {
    let draft = siblings.iter().any(|s| s.id == id && s.draft);
    (siblings.iter())
        .filter(|s| s.candidate)
        .any(|s| match s.deleted_seq {
            None => (s.draft, s.id) < (draft, id),
            Some(seq) => !s.draft && s.id < id && seq >= id,
        })
}

/// The child that continues its parent's window: the lowest-id visible candidate (a draft only
/// when nothing sent is there), unless it is a user message that forked off itself (rule 3), in
/// which case the window ends at the parent.
pub(crate) fn continuation(children: &[Child]) -> Option<NodeId> {
    let first = (children.iter())
        .filter(|c| c.candidate && c.deleted_seq.is_none())
        .min_by_key(|c| (c.draft, c.id))?;
    let forked = first.user && forked_off(children, first.id);
    (!forked).then_some(first.id)
}

/// Single source of truth for whether a message (its first attempt) starts a new window:
/// 1. a root node (`parent_id.is_none()`),
/// 2. a node explicitly marked as a branch/fork head (`is_marked_head`), or
/// 3. a user node that forked off its parent's window ([`forked_off`]: `forked`).
#[inline]
pub(crate) fn is_window_boundary(
    parent_id: Option<NodeId>,
    is_marked_head: bool,
    forked: bool,
) -> bool {
    parent_id.is_none() || is_marked_head || forked
}

/// The epoch a window is in (ADR 0015, amended by FIX2): the epoch of its last message, unless
/// cleared since. The largest of its `window_epochs` row (`cleared`, if it was ever cleared), its
/// head's own epoch (`head`: a branch starts in its parent's epoch), and the epoch of the last
/// node on its line (`last`). Nodes are stored at their window's epoch, so `last` only wins
/// when a restore split a line off into a window of its own: that line stays in the epoch it
/// was in instead of falling back to its head's (BR5). [`Store::window_epoch`] and
/// [`Store::current_window_sessions`] both use it.
pub(crate) fn line_epoch(cleared: Option<u32>, head: u32, last: u32) -> u32 {
    cleared.unwrap_or(0).max(head).max(last)
}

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

/// [`Store::window_children`]'s query: every child of `?1` by its first attempt, deleted ones
/// included, by id. Each window walk runs it once per node, so it must use the
/// `nodes(parent_id)` index.
pub(super) const WINDOW_CHILDREN: &str = "SELECT id, deleted_seq, role = 'user', status = 'draft'
    FROM nodes WHERE parent_id = ?1 AND resend_of IS NULL ORDER BY id";

/// The way from a window's head down to one of its nodes.
pub struct WindowPath {
    /// The window: its head's first attempt.
    pub head: NodeId,
    /// The node is on the window's line: no message on the way was replaced.
    pub stands: bool,
}

/// What the window rule asks of message `?1`: its parent, whether the user wrote it, its first
/// attempt when it is another one, and whether it was replaced. Never the content: a turn walks its
/// chat several times, and reading every message whole each time made a send slower with each turn.
const WINDOW_STEP: &str =
    "SELECT parent_id, role = 'user', resend_of, replaced FROM nodes WHERE id = ?1";

impl Store {
    /// True when `id` is explicitly marked as a branch/fork window head via
    /// `window:<id>/permission_mode` (ADR 0013).
    pub fn is_marked_window_head(&self, id: NodeId) -> DbResult<bool> {
        Ok(self
            .get_setting(&format!("window:{id}"), "permission_mode")?
            .is_some())
    }

    /// Every child of `parent_id`, deleted ones included, ordered by id, as the window rule
    /// sees them.
    fn window_children(&self, parent_id: NodeId) -> DbResult<Vec<Child>> {
        let rows: Vec<(NodeId, Option<NodeId>, bool, bool)> = {
            let db = self.db();
            let mut stmt = db.prepare_cached(WINDOW_CHILDREN)?;
            stmt.query_map([parent_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<DbResult<_>>()?
        };
        rows.into_iter()
            .map(|(id, deleted_seq, user, draft)| {
                Ok(Child {
                    id,
                    deleted_seq,
                    candidate: !self.is_marked_window_head(id)?,
                    user,
                    draft,
                })
            })
            .collect()
    }

    /// The message that continues `parent_id`'s own window ([`continuation`]), by its first
    /// attempt.
    pub fn window_continuation(&self, parent_id: NodeId) -> DbResult<Option<NodeId>> {
        Ok(continuation(&self.window_children(parent_id)?))
    }

    /// True when a new unmarked child of `parent_id` would fork off its window instead of
    /// continuing it: a visible, sent candidate child already continues it, or forked off beside a
    /// continuation since deleted (`turn.send` then marks the new child a window head).
    pub fn child_left(&self, parent_id: NodeId) -> DbResult<bool> {
        Ok((self.window_children(parent_id)?.iter())
            .any(|c| c.candidate && !c.draft && c.deleted_seq.is_none()))
    }

    /// The way from the head of `node_id`'s window down to it, or `None` when there is no such
    /// node: walks up to the nearest [`is_window_boundary`]. A retry or an edit is in the window
    /// of the message it asks again (ADR 0024).
    pub fn window_path(&self, node_id: NodeId) -> DbResult<Option<WindowPath>> {
        let mut path: Option<WindowPath> = None;
        let mut next = Some(node_id);
        while let Some(at) = next {
            let step: Option<(Option<NodeId>, bool, Option<NodeId>, bool)> = (self.db())
                .prepare_cached(WINDOW_STEP)?
                .query_row([at], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .optional()?;
            // Only `node_id` can be missing (a parent is a foreign key).
            let Some((parent, user, resend_of, replaced)) = step else {
                break;
            };
            let id = resend_of.unwrap_or(at);
            let marked = self.is_marked_window_head(id)?;
            let forked = match parent {
                Some(p) if !marked && user => forked_off(&self.window_children(p)?, id),
                _ => false,
            };
            path = Some(WindowPath {
                head: id,
                stands: !replaced && path.is_none_or(|p| p.stands),
            });
            next = parent.filter(|_| !is_window_boundary(parent, marked, forked));
        }
        Ok(path)
    }

    /// Head node of the chat or branch window `node_id` belongs to (its first attempt), or `None`
    /// if `node_id` does not exist.
    pub fn window_head(&self, node_id: NodeId) -> DbResult<Option<NodeId>> {
        Ok(self.window_path(node_id)?.map(|p| p.head))
    }

    /// Walk down window `head`'s own line: the standing attempt at its head's message, then at
    /// each message that continues it ([`Store::window_continuation`]).
    pub fn window_line(&self, head: NodeId) -> DbResult<Vec<Node>> {
        (self.window_line_ids(head)?.into_iter())
            .filter_map(|id| self.get_node(id).transpose())
            .collect()
    }

    /// [`Store::window_line`] by id, for who needs a few of its nodes: no message is read.
    pub fn window_line_ids(&self, head: NodeId) -> DbResult<Vec<NodeId>> {
        let mut line = Vec::new();
        let mut next = Some(head);
        while let Some(first) = next {
            let cur = self.standing(first)?;
            next = self.window_continuation(cur)?;
            line.push(cur);
        }
        Ok(line)
    }

    /// Every node of window `head`, replaced attempts and what follows them included.
    pub fn window_nodes(&self, head: NodeId) -> DbResult<Vec<Node>> {
        let mut nodes = Vec::new();
        let mut messages = vec![head];
        while let Some(first) = messages.pop() {
            for id in self.attempts(first)? {
                messages.extend(self.window_continuation(id)?);
                nodes.extend(self.get_node(id)?);
            }
        }
        Ok(nodes)
    }

    /// Current `session_epoch` for window `head` ([`line_epoch`]): walks `head`'s
    /// [`Store::window_line`] for its last node, so it costs one line walk.
    pub fn window_epoch(&self, head: NodeId) -> DbResult<u32> {
        let line = self.window_line_ids(head)?;
        let epoch_of = |id: Option<&NodeId>| -> DbResult<u32> {
            let node = id.map(|id| self.get_node(*id)).transpose()?.flatten();
            Ok(node.map_or(0, |n| n.content.session_epoch))
        };
        let cleared: Option<u32> = (self.db())
            .query_row(
                "SELECT session_epoch FROM window_epochs WHERE window_head = ?1",
                [head],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .map(|e| e as u32);
        Ok(line_epoch(
            cleared,
            epoch_of(line.first())?,
            epoch_of(line.last())?,
        ))
    }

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

    fn user_or_reply(store: &Store, proj: i64, parent: Option<NodeId>, role: Role) -> NodeId {
        store
            .insert_node(proj, parent, role, NodeStatus::Done, NodeContent::default())
            .unwrap()
            .id
    }

    /// Set a node's `created_at` or `deleted_at` to `ms`: the clock the window rule must ignore.
    fn set_clock(store: &Store, id: NodeId, column: &str, ms: i64) {
        let sql = format!("UPDATE nodes SET {column} = ?2 WHERE id = ?1");
        assert_eq!(store.db().execute(&sql, params![id, ms]).unwrap(), 1);
    }

    /// F1a: a fork made before C23d has no `window:<id>` mark; it is a window because its parent
    /// already had a continuation. Deleting that continuation later must not make the fork the
    /// continuation of the parent's window (inheriting its Bypass and epoch).
    #[test]
    fn an_old_fork_stays_its_own_window_after_its_parents_continuation_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/old-fork", "demo").unwrap().id;
        let r = user_or_reply(&store, proj, None, Role::User);
        let a1 = user_or_reply(&store, proj, Some(r), Role::Assistant);
        let u2 = user_or_reply(&store, proj, Some(a1), Role::User);
        user_or_reply(&store, proj, Some(u2), Role::Assistant);
        let fork = user_or_reply(&store, proj, Some(a1), Role::User);
        let fork_reply = user_or_reply(&store, proj, Some(fork), Role::Assistant);
        store
            .set_setting(&format!("window:{r}"), "permission_mode", &json!("bypass"))
            .unwrap();
        assert_eq!(store.window_head(fork).unwrap(), Some(fork));

        assert!(store.soft_delete_node(u2).unwrap());
        assert_eq!(store.window_head(fork).unwrap(), Some(fork));
        assert_eq!(store.window_head(fork_reply).unwrap(), Some(fork));
        let line: Vec<NodeId> = store.window_line(r).unwrap().iter().map(|n| n.id).collect();
        assert_eq!(line, [r, a1]);
        // A visible child already left `a1`: a new message from it forks too.
        assert!(store.child_left(a1).unwrap());
    }

    /// The other order: the last message deleted, then a new one sent from the same reply. Nothing
    /// forked off while the deleted one lived, so the new message continues the window.
    #[test]
    fn a_message_sent_after_the_continuation_was_deleted_continues_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/resent", "demo").unwrap().id;
        let r = user_or_reply(&store, proj, None, Role::User);
        let a1 = user_or_reply(&store, proj, Some(r), Role::Assistant);
        let u2 = user_or_reply(&store, proj, Some(a1), Role::User);
        assert!(store.soft_delete_node(u2).unwrap());
        assert!(!store.child_left(a1).unwrap());
        let u3 = user_or_reply(&store, proj, Some(a1), Role::User);
        assert_eq!(store.window_head(u3).unwrap(), Some(r));
        let line: Vec<NodeId> = store.window_line(r).unwrap().iter().map(|n| n.id).collect();
        assert_eq!(line, [r, a1, u3]);
    }

    /// The clock stepped back between an old fork's creation and its sibling's deletion: the
    /// deletion still comes after the fork, so the fork stays a window of its own (R-C6).
    #[test]
    fn a_clock_step_back_does_not_make_an_old_fork_the_continuation() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/clock-step", "demo").unwrap().id;
        let r = user_or_reply(&store, proj, None, Role::User);
        let a1 = user_or_reply(&store, proj, Some(r), Role::Assistant);
        let u2 = user_or_reply(&store, proj, Some(a1), Role::User);
        let fork = user_or_reply(&store, proj, Some(a1), Role::User);
        set_clock(&store, fork, "created_at", 5_000);
        assert!(store.soft_delete_node(u2).unwrap());
        set_clock(&store, u2, "deleted_at", 1_000);
        assert_eq!(store.window_head(fork).unwrap(), Some(fork));
        let line: Vec<NodeId> = store.window_line(r).unwrap().iter().map(|n| n.id).collect();
        assert_eq!(line, [r, a1]);
    }

    /// A message sent in the same millisecond as the deletion before it continues the window,
    /// like any message sent after the deletion (R-C6).
    #[test]
    fn a_message_sent_in_the_deletions_millisecond_continues_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/same-ms", "demo").unwrap().id;
        let r = user_or_reply(&store, proj, None, Role::User);
        let a1 = user_or_reply(&store, proj, Some(r), Role::Assistant);
        let u2 = user_or_reply(&store, proj, Some(a1), Role::User);
        assert!(store.soft_delete_node(u2).unwrap());
        set_clock(&store, u2, "deleted_at", 7_000);
        let u3 = user_or_reply(&store, proj, Some(a1), Role::User);
        set_clock(&store, u3, "created_at", 7_000);
        assert_eq!(store.window_head(u3).unwrap(), Some(r));
        let line: Vec<NodeId> = store.window_line(r).unwrap().iter().map(|n| n.id).collect();
        assert_eq!(line, [r, a1, u3]);
        assert!(store.current_window_sessions().unwrap().is_empty());
    }

    /// R-F3: an old fork (no mark) is a window only while the sibling it forked beside is in
    /// `nodes`. Purging that deleted sibling must not make the fork the continuation of a Bypass
    /// parent. `late` forked beside `fork` after the sibling's deletion: marking `fork` first must
    /// not turn `late` into the continuation either.
    #[test]
    fn an_old_fork_stays_in_ask_after_its_deleted_sibling_is_purged() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/purged-sibling", "demo").unwrap().id;
        let r = user_or_reply(&store, proj, None, Role::User);
        let a1 = user_or_reply(&store, proj, Some(r), Role::Assistant);
        let u2 = user_or_reply(&store, proj, Some(a1), Role::User);
        user_or_reply(&store, proj, Some(u2), Role::Assistant);
        let fork = user_or_reply(&store, proj, Some(a1), Role::User);
        let fork_reply = user_or_reply(&store, proj, Some(fork), Role::Assistant);
        store
            .set_setting(&format!("window:{r}"), "permission_mode", &json!("bypass"))
            .unwrap();
        assert!(store.soft_delete_node(u2).unwrap());
        let late = user_or_reply(&store, proj, Some(a1), Role::User);

        assert!(store.purge_deleted(i64::MAX).unwrap() > 0);
        assert!(store.get_node(u2).unwrap().is_none(), "u2 was purged");
        for (node, head) in [(fork, fork), (fork_reply, fork), (late, late)] {
            assert_eq!(store.window_head(node).unwrap(), Some(head), "node {node}");
            let mode = crate::features::mode::get_for_head(&store, head).unwrap();
            assert_eq!(mode, clerse_protocol::PermissionMode::Auto, "node {node}");
        }
        let line: Vec<NodeId> = store.window_line(r).unwrap().iter().map(|n| n.id).collect();
        assert_eq!(line, [r, a1]);
    }

    /// A purge marks the user children rule 3 classifies as forked off today, all at once,
    /// and nothing else; a mode already picked is kept.
    #[test]
    fn a_purge_marks_the_forks_it_would_unfork_as_window_heads() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        store.db().execute_batch(
            r#"INSERT INTO projects (id, path, name, created_at) VALUES (1, '/a', 'a', 0);
             INSERT INTO nodes (id, project_id, parent_id, role, status, content_json, created_at, updated_at, deleted_at, deleted_seq) VALUES
                 (1, 1, NULL, 'user', 'done', '{}', 1, 1, NULL, NULL),
                 (2, 1, 1, 'assistant', 'done', '{}', 2, 2, NULL, NULL),
                 (3, 1, 2, 'user', 'done', '{}', 3, 3, 9, 4),               -- deleted after 4 was made
                 (4, 1, 2, 'user', 'done', '{}', 4, 4, NULL, NULL),         -- forked beside 3
                 (5, 1, 2, 'user', 'done', '{}', 5, 5, NULL, NULL),         -- forked beside 4
                 (7, 1, 2, 'user', 'done', '{}', 7, 7, NULL, NULL),         -- the user set Bypass
                 (8, 1, 1, 'assistant', 'done', '{}', 8, 8, NULL, NULL),    -- not a user node
                 (9, 1, 8, 'user', 'done', '{}', 9, 9, 10, 9),
                 (11, 1, 8, 'user', 'done', '{}', 11, 11, NULL, NULL),      -- sent after 9's deletion
                 (12, 1, 4, 'assistant', 'done', '{}', 12, 12, NULL, NULL),
                 (13, 1, 12, 'user', 'draft', '{}', 13, 13, NULL, NULL),    -- ranks after 14
                 (14, 1, 12, 'user', 'done', '{}', 14, 14, NULL, NULL);
             INSERT INTO nodes (id, project_id, parent_id, role, status, content_json, created_at, updated_at, resend_of, replaced)
                 VALUES (6, 1, 2, 'user', 'done', '{}', 6, 6, 5, 1);                      -- a retry of 5
             INSERT INTO settings (scope, key, value_json) VALUES
                 ('window:1', 'permission_mode', '"bypass"'),
                 ('window:7', 'permission_mode', '"bypass"');"#,
        )
        .unwrap();
        store.purge_deleted(100).unwrap();
        let mode =
            |id: NodeId| (store.get_setting(&format!("window:{id}"), "permission_mode")).unwrap();
        for id in [4, 5, 13] {
            assert_eq!(mode(id), Some(json!("auto")), "node {id}");
        }
        assert_eq!(mode(7), Some(json!("bypass")), "a picked mode is kept");
        assert_eq!(mode(1), Some(json!("bypass")), "the root keeps its own");
        for id in [6, 8, 11, 14] {
            assert_eq!(mode(id), None, "node {id} did not fork off");
        }
        assert_eq!(store.window_head(11).unwrap(), Some(1));
    }

    #[test]
    fn window_boundary_functions_agree_on_random_dags() {
        let mut rng = Rng(0x5EED_CAFE_B1F1_0001);
        // Rule 4 cases the trials reached: a deleted candidate sibling that was still there when a
        // later node was made, one deleted before it, and a restored node.
        let (mut deleted_after_made, mut deleted_before_made, mut restores) = (0, 0, 0);
        // Lines whose epoch comes from their last node (FIX2): a restore split them off.
        let mut split_lines = 0;
        // Retries and edits under a reply (ADR 0024).
        let mut retries = 0;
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
            let mut deleted: Vec<NodeId> = Vec::new();
            // Every third trial starts from the BR5 sequence and its restore (FIX2): a line split
            // off after a clear, which the random steps alone almost never build.
            if trial % 3 == 0 {
                let b = br5_steps(&store, proj.id, true);
                assert!(store.restore_node(b.old).unwrap());
                restores += 1;
                users.extend([b.r, b.old, b.c, b.u2]);
                assistants.extend([b.a1, b.old_a, b.c_a, b.a2]);
                user_has_asst.extend([b.r, b.old, b.c, b.u2]);
            }

            let n_steps = 10 + rng.below(25);
            for _ in 0..n_steps {
                let make_root = users.is_empty() || rng.chance(1, 7);
                if make_root {
                    // A retry is a sibling of what it asks again: here, of another root.
                    let resend_of = (users.iter().copied())
                        .find(|&u| store.get_node(u).unwrap().unwrap().parent_id.is_none())
                        .filter(|_| rng.chance(1, 4));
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
                    let siblings: Vec<NodeId> = (users.iter().copied())
                        .filter(|&u| {
                            let u = store.get_node(u).unwrap().unwrap();
                            u.parent_id == Some(aid) && !store.is_hidden(u.id).unwrap()
                        })
                        .collect();
                    let is_resend = !siblings.is_empty() && rng.chance(1, 3);
                    let resend_of = is_resend.then(|| siblings[rng.below(siblings.len())]);
                    retries += usize::from(is_resend);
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
                                &json!("auto"),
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
                            .clear_window(head, next_epoch, "/tmp/rand-dag", &[], &[], 1_000)
                            .unwrap();
                    }
                }

                // Randomly soft-delete a non-root node.
                if users.len() > 2 && rng.chance(1, 10) {
                    let pick = users[rng.below(users.len())];
                    if let Some(n) = store.get_node(pick).unwrap()
                        && n.parent_id.is_some()
                        && store.soft_delete_node(pick).unwrap()
                    {
                        deleted.push(pick);
                    }
                }

                // Randomly bring an older attempt back.
                if !users.is_empty() && rng.chance(1, 6) {
                    let attempts = store.attempts(users[rng.below(users.len())]).unwrap();
                    store.stand(attempts[rng.below(attempts.len())]).unwrap();
                }

                // Randomly restore a soft-deleted node.
                if !deleted.is_empty() && rng.chance(1, 6) {
                    let id = deleted.swap_remove(rng.below(deleted.len()));
                    assert!(store.restore_node(id).unwrap());
                    restores += 1;
                }
            }

            // Scramble the clock: the window rule must order creation and deletion by id alone.
            let max_id: NodeId = (store.db())
                .query_row("SELECT MAX(id) FROM nodes", [], |r| r.get(0))
                .unwrap();
            for id in 1..=max_id {
                let (created, deleted) = ((rng.next() % 1000) as i64, (rng.next() % 1000) as i64);
                set_clock(&store, id, "created_at", created);
                store
                    .db()
                    .execute(
                        "UPDATE nodes SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NOT NULL",
                        params![id, deleted],
                    )
                    .unwrap();
            }
            for n in store.list_visible_nodes(proj.id).unwrap() {
                let Some(p) = n.parent_id.filter(|_| n.role == Role::User) else {
                    continue;
                };
                for s in store.window_children(p).unwrap() {
                    match s.deleted_seq {
                        Some(seq) if s.candidate && s.id < n.id && seq >= n.id => {
                            deleted_after_made += 1
                        }
                        Some(_) if s.candidate && s.id < n.id => deleted_before_made += 1,
                        _ => {}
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
                    Some(store.standing(h).unwrap()),
                    "trial {trial}: window_line({h}) must start with the standing attempt at {h}"
                );
                let all = store.window_nodes(h).unwrap();
                assert!(
                    all.iter().any(|x| x.id == n.id),
                    "trial {trial}: visible node {} has window_head {h} but is missing from window_nodes({h}): {:?}",
                    n.id,
                    all.iter().map(|x| x.id).collect::<Vec<_>>()
                );
                // On the line exactly when nothing on the way to it was replaced.
                assert_eq!(
                    line.iter().any(|x| x.id == n.id),
                    store.window_path(n.id).unwrap().unwrap().stands,
                    "trial {trial}: node {} and the line of {h}",
                    n.id
                );
            }

            // Compute expected protected sessions directly from `window_head` + `window_nodes`.
            let mut expected_sessions: HashSet<String> = HashSet::new();
            for &h in &heads {
                let all = store.window_nodes(h).unwrap();
                for x in &all {
                    assert_eq!(
                        store.window_head(x.id).unwrap(),
                        Some(h),
                        "trial {trial}: node {} in window_nodes({h}) must resolve back to {h}",
                        x.id
                    );
                }
                let cur_epoch = store.window_epoch(h).unwrap();
                let row: Option<u32> = (store.db())
                    .query_row(
                        "SELECT session_epoch FROM window_epochs WHERE window_head = ?1",
                        [h],
                        |r| r.get::<_, i64>(0),
                    )
                    .optional()
                    .unwrap()
                    .map(|e| e as u32);
                let head_node = store.get_node(h).unwrap().unwrap();
                if cur_epoch > row.unwrap_or(0).max(head_node.content.session_epoch) {
                    split_lines += 1; // the last node's epoch won (a restore split the line off)
                }
                // What a turn at the end of each line through the attempts resumes.
                let sids: Vec<String> = (all.iter())
                    .filter(|x| store.window_continuation(x.id).unwrap().is_none())
                    .filter_map(|end| {
                        (store.path(end.id).unwrap().into_iter())
                            .filter(|x| store.window_head(x.id).unwrap() == Some(h))
                            .rfind(|x| x.session_epoch == cur_epoch && x.has_session)
                            .and_then(|x| store.get_node(x.id).unwrap()?.claude_session_id)
                    })
                    .collect();
                if sids.is_empty()
                    && head_node.status == NodeStatus::Draft
                    && let Some(pid) = head_node.parent_id
                    && let Some(parent) = store.get_node(pid).unwrap()
                    && !store.is_hidden(pid).unwrap()
                    && parent.content.session_epoch == cur_epoch
                {
                    expected_sessions.extend(parent.claude_session_id);
                }
                expected_sessions.extend(sids);
            }

            let actual_sessions = store.current_window_sessions().unwrap();
            assert_eq!(
                actual_sessions, expected_sessions,
                "trial {trial}: current_window_sessions diverged from window_head + window_nodes"
            );
        }
        assert!(
            deleted_after_made > 0 && deleted_before_made > 0 && restores > 0,
            "the trials must reach every rule-3 case: {deleted_after_made} deleted after a \
             sibling was made, {deleted_before_made} before, {restores} restores"
        );
        assert!(
            split_lines > 0,
            "no trial reached a line split off after a clear"
        );
        assert!(retries > 20, "only {retries} retries under a reply");
    }

    /// A draft whose window mark is missing takes the chat's next slot only while nothing sent
    /// is there, as in the UI (`thread_map`).
    #[test]
    fn an_unmarked_draft_ranks_after_every_sent_message() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/draft", "demo").unwrap().id;
        let r = at(&store, proj, None, Role::User, 0, None);
        let a1 = at(&store, proj, Some(r), Role::Assistant, 0, Some("s0"));
        let (user, status) = (Role::User, NodeStatus::Draft);
        let draft = at_status(&store, proj, Some(a1), user, status, 0, None);
        let next = |s: &Store| s.window_continuation(a1).unwrap();
        assert_eq!((next(&store), mode_of(&store, draft).0), (Some(draft), r));
        assert!(!store.child_left(a1).unwrap(), "the next send continues r");

        let u2 = at(&store, proj, Some(a1), Role::User, 0, None);
        let a2 = at(&store, proj, Some(u2), Role::Assistant, 0, Some("s1"));
        assert_eq!(next(&store), Some(u2));
        assert_eq!(mode_of(&store, a2).0, r, "the sent message is r's own");
        assert_eq!(mode_of(&store, draft).0, draft, "the draft is a branch");
        assert!(store.child_left(a1).unwrap());
        assert_eq!(store.line_tip(a1).unwrap(), Some(a2));
        // The draft waits to resume s0; r is at s1.
        assert_eq!(sessions(&store), set(&["s0", "s1"]));
        // Nor does a draft deleted later turn u2 into a fork.
        assert!(store.soft_delete_node(draft).unwrap());
        assert_eq!((next(&store), mode_of(&store, a2).0), (Some(u2), r));
    }

    // ---------- FIX2: a restore after `/clear` (BR1 / BR5, ADR 0015 amendment) ----------

    /// A node with `status` stored at `epoch`, with session `sid` if given.
    fn at_status(
        store: &Store,
        proj: i64,
        parent: Option<NodeId>,
        role: Role,
        status: NodeStatus,
        epoch: u32,
        sid: Option<&str>,
    ) -> NodeId {
        let content = NodeContent {
            session_epoch: epoch,
            ..Default::default()
        };
        let mut n = store
            .insert_node(proj, parent, role, status, content)
            .unwrap();
        if let Some(sid) = sid {
            n.claude_session_id = Some(sid.into());
            store.save_node(&n).unwrap();
        }
        n.id
    }

    /// A finished node stored at `epoch`.
    fn at(
        store: &Store,
        proj: i64,
        parent: Option<NodeId>,
        role: Role,
        epoch: u32,
        sid: Option<&str>,
    ) -> NodeId {
        at_status(store, proj, parent, role, NodeStatus::Done, epoch, sid)
    }

    /// What `turn.send` from `tip` would use: its window's epoch, and the ids of the chain's tail
    /// in that epoch (the context it resumes; empty = a fresh session).
    fn context_of(store: &Store, tip: NodeId) -> (u32, Vec<NodeId>) {
        let head = store.window_head(tip).unwrap().unwrap();
        let epoch = store.window_epoch(head).unwrap();
        let chain = store.path(tip).unwrap();
        let tail = crate::features::clear::epoch_suffix(&chain, epoch);
        (epoch, tail.iter().map(|n| n.id).collect())
    }

    /// The window `id` is in and that window's stored mode (`None` = Ask).
    fn mode_of(store: &Store, id: NodeId) -> (NodeId, Option<Value>) {
        let head = store.window_head(id).unwrap().unwrap();
        let mode = (store.get_setting(&format!("window:{head}"), "permission_mode")).unwrap();
        (head, mode)
    }

    fn sessions(store: &Store) -> HashSet<String> {
        store.current_window_sessions().unwrap()
    }

    fn set(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    struct Br5 {
        r: NodeId,
        a1: NodeId,
        old: NodeId,
        old_a: NodeId,
        c: NodeId,
        c_a: NodeId,
        u2: NodeId,
        a2: NodeId,
    }

    /// The plan's sequence up to the restore: `r` set to Bypass; send q1, send "old" from `a1`,
    /// delete `old`, send `c` from `a1` (it continues `r`), clear `r` (s0 replaced), send `u2`
    /// from `c_a` (epoch 1, session s1). Checks after every step that each node is in `r`'s
    /// Bypass window. With `u2: false` it stops right after the clear.
    fn br5_steps(store: &Store, proj: i64, u2: bool) -> Br5 {
        let bypass = Some(json!("bypass"));
        let r = at(store, proj, None, Role::User, 0, None);
        (store.set_setting(&format!("window:{r}"), "permission_mode", &json!("bypass"))).unwrap();
        let a1 = at(store, proj, Some(r), Role::Assistant, 0, Some("s0"));
        let old = at(store, proj, Some(a1), Role::User, 0, None);
        let old_a = at(store, proj, Some(old), Role::Assistant, 0, Some("s0"));
        for id in [r, a1, old, old_a] {
            assert_eq!(mode_of(store, id), (r, bypass.clone()), "step 2, node {id}");
        }
        assert!(store.soft_delete_node(old).unwrap());
        assert!(!store.child_left(a1).unwrap(), "step 4's send continues r");
        let c = at(store, proj, Some(a1), Role::User, 0, None);
        let c_a = at(store, proj, Some(c), Role::Assistant, 0, Some("s0"));
        for id in [r, a1, c, c_a] {
            assert_eq!(mode_of(store, id), (r, bypass.clone()), "step 4, node {id}");
        }
        let epoch = store.window_epoch(r).unwrap() + 1;
        (store.clear_window(r, epoch, "/tmp/fix2", &[(1, "s0".into())], &[], 1_000)).unwrap();
        assert_eq!(
            context_of(store, c_a),
            (1, vec![]),
            "step 5: the clear starts fresh"
        );
        let (mut u2_id, mut a2_id) = (0, 0);
        if u2 {
            u2_id = at(store, proj, Some(c_a), Role::User, 1, None);
            a2_id = at(store, proj, Some(u2_id), Role::Assistant, 1, Some("s1"));
            assert_eq!(context_of(store, a2_id), (1, vec![u2_id, a2_id]), "step 6");
            for id in [r, a1, c, c_a, u2_id, a2_id] {
                assert_eq!(mode_of(store, id), (r, bypass.clone()), "step 6, node {id}");
            }
        }
        Br5 {
            r,
            a1,
            old,
            old_a,
            c,
            c_a,
            u2: u2_id,
            a2: a2_id,
        }
    }

    /// BR1 / BR5: the restore splits line `c` off into its own window (head `c`, made at epoch 0).
    /// Its next turn must keep the epoch-1 context it had (resume s1), not start with none.
    #[test]
    fn a_restore_after_clear_keeps_the_newer_lines_context() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/fix2", "demo").unwrap().id;
        let b = br5_steps(&store, proj, true);
        let bypass = Some(json!("bypass"));

        // Step 7: the old line continues r (Bypass; r was cleared, so it starts fresh); line c
        // forks off in Ask and keeps its own epoch-1 context.
        assert!(store.restore_node(b.old).unwrap());
        for id in [b.r, b.a1, b.old, b.old_a] {
            assert_eq!(
                mode_of(&store, id),
                (b.r, bypass.clone()),
                "step 7, node {id}"
            );
        }
        for id in [b.c, b.c_a, b.u2, b.a2] {
            assert_eq!(mode_of(&store, id), (b.c, None), "step 7, node {id}");
        }
        assert_eq!(context_of(&store, b.old_a), (1, vec![]));
        assert_eq!(
            context_of(&store, b.a2),
            (1, vec![b.u2, b.a2]),
            "the next turn from a2 loses its context"
        );
        // The sweep keeps s1 (line c resumes it); no visible line resumes s0 any more.
        assert_eq!(sessions(&store), set(&["s1"]));

        // Step 8: u3 is stored at line c's epoch and resumes s1.
        let u3 = at(&store, proj, Some(b.a2), Role::User, 1, None);
        let a3 = at(&store, proj, Some(u3), Role::Assistant, 1, Some("s1"));
        assert_eq!(mode_of(&store, a3), (b.c, None));
        assert_eq!(context_of(&store, a3), (1, vec![b.u2, b.a2, u3, a3]));

        // Delete old again. The plan expected line c back in r (step 6), but the new deletion's
        // `deleted_seq` comes after c was made, so rule 3 keeps c forked off: line c stays its
        // own window in Ask (the window rule, untouched here), still at epoch 1 with its context.
        assert!(store.soft_delete_node(b.old).unwrap());
        for id in [b.c, b.c_a, b.u2, b.a2, u3, a3] {
            assert_eq!(mode_of(&store, id), (b.c, None), "undo, node {id}");
        }
        assert_eq!(context_of(&store, a3), (1, vec![b.u2, b.a2, u3, a3]));
        assert_eq!(sessions(&store), set(&["s1"]));
        // Redo: the same split as step 7.
        assert!(store.restore_node(b.old).unwrap());
        assert_eq!(mode_of(&store, a3), (b.c, None));
        assert_eq!(mode_of(&store, b.old_a), (b.r, bypass));
        assert_eq!(context_of(&store, a3), (1, vec![b.u2, b.a2, u3, a3]));
        assert_eq!(context_of(&store, b.old_a), (1, vec![]));

        // Clearing line c bumps c's own epoch from the one its line is in; r is untouched.
        assert_eq!(store.window_epoch(b.c).unwrap(), 1);
        (store.clear_window(b.c, 2, "/tmp/fix2", &[(1, "s1".into())], &[], 2_000)).unwrap();
        assert_eq!(context_of(&store, a3), (2, vec![]));
        assert_eq!(store.window_epoch(b.r).unwrap(), 1);
        assert_eq!(sessions(&store), HashSet::new());
    }

    /// Data written by the bug: after the restore, u3 went out bare and was stored at epoch 0 in
    /// a fresh session s2. Its line now ends at epoch 0, so it keeps resuming s2 (no second
    /// fresh start).
    #[test]
    fn a_line_that_already_started_fresh_after_the_restore_keeps_its_session() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/fix2", "demo").unwrap().id;
        let b = br5_steps(&store, proj, true);
        assert!(store.restore_node(b.old).unwrap());
        let u3 = at(&store, proj, Some(b.a2), Role::User, 0, None);
        let a3 = at(&store, proj, Some(u3), Role::Assistant, 0, Some("s2"));
        assert_eq!(context_of(&store, a3), (0, vec![u3, a3]));
        assert_eq!(sessions(&store), set(&["s2"]));
    }

    /// Restores nested in each other: delete old, send c, clear, send u2, delete c, send d,
    /// restore old, restore c. Three windows, each resuming its own context.
    #[test]
    fn nested_restores_after_clear_keep_each_lines_context() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/fix2", "demo").unwrap().id;
        let b = br5_steps(&store, proj, true);
        let bypass = Some(json!("bypass"));
        assert!(store.soft_delete_node(b.c).unwrap());
        assert!(!store.child_left(b.a1).unwrap(), "d continues r");
        let d = at(&store, proj, Some(b.a1), Role::User, 1, None);
        let d_a = at(&store, proj, Some(d), Role::Assistant, 1, Some("s2"));
        assert_eq!(mode_of(&store, d_a), (b.r, bypass.clone()));
        assert_eq!(context_of(&store, d_a), (1, vec![d, d_a]));

        assert!(store.restore_node(b.old).unwrap());
        assert!(store.restore_node(b.c).unwrap());
        assert_eq!(mode_of(&store, b.old_a), (b.r, bypass.clone()));
        assert_eq!(mode_of(&store, b.a2), (b.c, None));
        assert_eq!(mode_of(&store, d_a), (d, None));
        assert_eq!(context_of(&store, b.old_a), (1, vec![]));
        assert_eq!(context_of(&store, b.a2), (1, vec![b.u2, b.a2]));
        assert_eq!(context_of(&store, d_a), (1, vec![d, d_a]));
        assert_eq!(sessions(&store), set(&["s1", "s2"]));

        // Send from each tip, at its window's epoch.
        let mut tips = Vec::new();
        for (tip, sid) in [(b.old_a, "s3"), (b.a2, "s1"), (d_a, "s2")] {
            let head = store.window_head(tip).unwrap().unwrap();
            let epoch = store.window_epoch(head).unwrap();
            let u = at(&store, proj, Some(tip), Role::User, epoch, None);
            let a = at(&store, proj, Some(u), Role::Assistant, epoch, Some(sid));
            assert_eq!(store.window_head(a).unwrap(), Some(head));
            tips.push((u, a));
        }
        let [(u4, a4), (u5, a5), (u6, a6)] = tips[..] else {
            unreachable!()
        };
        assert_eq!(context_of(&store, a4), (1, vec![u4, a4]));
        assert_eq!(context_of(&store, a5), (1, vec![b.u2, b.a2, u5, a5]));
        assert_eq!(context_of(&store, a6), (1, vec![d, d_a, u6, a6]));
        assert_eq!(mode_of(&store, a4), (b.r, bypass));
        assert_eq!(mode_of(&store, a5), (b.c, None));
        assert_eq!(mode_of(&store, a6), (d, None));
        assert_eq!(sessions(&store), set(&["s1", "s2", "s3"]));
    }

    /// Not settled by the plan: the restore comes after the clear but before any message at the
    /// new epoch. Line c then ends at epoch 0 and has no clear row of its own, so the epoch rule
    /// gives 0 and its next turn resumes the cleared session s0 (as before FIX2). The sweep must
    /// then keep s0 while that line would resume it.
    #[test]
    fn a_restore_before_any_message_after_clear_resumes_the_cleared_session_and_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/fix2", "demo").unwrap().id;
        let b = br5_steps(&store, proj, false);
        assert!(store.restore_node(b.old).unwrap());
        assert_eq!(mode_of(&store, b.c_a), (b.c, None));
        assert_eq!(mode_of(&store, b.old_a), (b.r, Some(json!("bypass"))));
        assert_eq!(context_of(&store, b.old_a), (1, vec![]));
        assert_eq!(context_of(&store, b.c_a), (0, vec![b.r, b.a1, b.c, b.c_a]));
        assert_eq!(sessions(&store), set(&["s0"]));

        let transcripts = dir.path().join("transcripts");
        let late = 1_000 + crate::features::clear::RETENTION_MS + 1;
        let report = crate::features::clear::sweep_replaced_sessions(&store, &transcripts, late);
        assert_eq!((report.protected_current, report.deleted), (1, 0));
        assert_eq!(
            store.list_replaced_sessions().unwrap().len(),
            1,
            "s0 is kept"
        );
    }

    /// Not settled by the plan: the last message of the split-off line failed, was cancelled, or
    /// is still streaming; or it was re-sent (several attempts). Every node is stored at its
    /// window's epoch when sent, so the status changes nothing, and neither does a retry.
    #[test]
    fn a_failed_streaming_or_resent_last_message_keeps_the_lines_epoch() {
        for status in [NodeStatus::Error, NodeStatus::Streaming] {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(&dir.path().join("clerse.db")).unwrap();
            let proj = store.add_project("/tmp/fix2", "demo").unwrap().id;
            let b = br5_steps(&store, proj, true);
            assert!(store.restore_node(b.old).unwrap());
            let u3 = at(&store, proj, Some(b.a2), Role::User, 1, None);
            let a3 = at_status(&store, proj, Some(u3), Role::Assistant, status, 1, None);
            assert_eq!(mode_of(&store, a3), (b.c, None), "{status:?}");
            assert_eq!(context_of(&store, a3), (1, vec![b.u2, b.a2, u3, a3]));
            assert_eq!(sessions(&store), set(&["s1"]), "{status:?}");

            // Two more attempts at u3: the same window; undo can still bring each one back.
            for sid in ["s4", "s5"] {
                let content = NodeContent {
                    resend_of: Some(u3),
                    session_epoch: 1,
                    ..Default::default()
                };
                let (role, st) = (Role::User, NodeStatus::Done);
                let r = store
                    .insert_node(proj, Some(b.a2), role, st, content)
                    .unwrap();
                let ra = at(&store, proj, Some(r.id), Role::Assistant, 1, Some(sid));
                assert_eq!(mode_of(&store, ra), (b.c, None));
                assert_eq!(context_of(&store, ra), (1, vec![b.u2, b.a2, r.id, ra]));
                let line = store.window_line(b.c).unwrap();
                assert_eq!(line.last().map(|n| n.id), Some(ra));
            }
            assert_eq!(context_of(&store, a3), (1, vec![b.u2, b.a2, u3, a3]));
            assert_eq!(sessions(&store), set(&["s1", "s4", "s5"]), "{status:?}");
        }
    }

    /// A branch that `/clear` cut loose still goes on with what it was made from: the sweep keeps
    /// that session while the branch is not sent, also when the old chat is deleted.
    #[test]
    fn an_unsent_branch_cut_loose_keeps_the_session_it_goes_on_from() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("cut.db")).unwrap();
        let proj = store.add_project("/tmp/cut", "cut").unwrap().id;
        let root = at(&store, proj, None, Role::User, 0, None);
        let reply = at(&store, proj, Some(root), Role::Assistant, 0, Some("s0"));
        let (user, draft) = (Role::User, NodeStatus::Draft);
        let branch = at_status(&store, proj, Some(reply), user, draft, 0, None);
        (store.set_setting(
            &format!("window:{branch}"),
            "permission_mode",
            &json!("auto"),
        ))
        .unwrap();
        (store.clear_window(root, 1, "/tmp/cut", &[(1, "s0".into())], &[branch], 1_000)).unwrap();

        let ids =
            |steps: Vec<crate::data::store::Step>| steps.iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(ids(store.path(branch).unwrap()), [branch]);
        assert_eq!(ids(store.context(branch).unwrap()), [root, reply, branch]);
        store.soft_delete_node(root).unwrap();
        assert_eq!(sessions(&store), set(&["s0"]));
        // Deleted for good, the old chat is nobody's context any more.
        store.purge_deleted(i64::MAX).unwrap();
        assert_eq!(ids(store.context(branch).unwrap()), [branch]);
        assert_eq!(sessions(&store), set(&[]));
    }

    /// Its plan is that of the task list it still has: at each attempt at its first message, until a
    /// `/clear` of its own.
    #[test]
    fn a_branch_cut_loose_keeps_the_plan_it_was_made_from() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("cut.db")).unwrap();
        let proj = store.add_project("/tmp/cut", "cut").unwrap().id;
        let (user, done) = (Role::User, NodeStatus::Done);
        let root = at_status(&store, proj, None, user, done, 0, None);
        let reply = at_status(&store, proj, Some(root), Role::Assistant, done, 0, None);
        let branch = at_status(&store, proj, Some(reply), user, done, 0, None);
        let task = json!({"id": "1", "subject": "a", "status": "pending"});
        let tasks: Vec<clerse_protocol::PlanTask> = vec![serde_json::from_value(task).unwrap()];
        (store.update_plan(reply, |plan, _| {
            plan.clone_from(&tasks);
            true
        }))
        .unwrap();
        (store.clear_window(root, 1, "/tmp/cut", &[], &[branch], 1_000)).unwrap();

        let attempt = NodeContent {
            resend_of: Some(branch),
            ..Default::default()
        };
        let retry = store.insert_node(proj, None, user, done, attempt).unwrap();
        let plan = |node| store.own_plan_at(node, 1).unwrap().map(|(tasks, _)| tasks);
        assert_eq!(
            [branch, retry.id].map(plan),
            [Some(tasks.clone()), Some(tasks)]
        );
        let afresh = at_status(&store, proj, Some(retry.id), user, done, 1, None);
        assert_eq!(plan(afresh), None);
    }
}
