//! The window rule (which messages are one chat or branch) and the walks that apply it.

use super::super::{DbResult, Store};
use clerse_protocol::{Node, NodeId};
use rusqlite::{Connection, OptionalExtension};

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

/// Whether message `$id` (a first attempt) is marked as the head of a window of its own, in SQL:
/// [`Store::is_marked_window_head`].
macro_rules! marked {
    ($id:literal) => {
        concat!(
            "EXISTS(SELECT 1 FROM settings WHERE scope = 'window:' || ",
            $id,
            " AND key = 'permission_mode' AND json_valid(value_json))"
        )
    };
}

/// [`Store::window_children`]'s query: every child of `?1` by its first attempt, deleted ones
/// included, by id.
pub(in crate::data::store) const WINDOW_CHILDREN: &str = concat!(
    "SELECT id, deleted_seq, ",
    marked!("nodes.id"),
    ", role = 'user', status = 'draft'
    FROM nodes WHERE parent_id = ?1 AND resend_of IS NULL ORDER BY id"
);

/// The way from a window's head down to one of its nodes.
pub struct WindowPath {
    /// The window: its head's first attempt.
    pub head: NodeId,
    /// The node is on the window's line: no message on the way was replaced.
    pub stands: bool,
}

/// The way up from message `?1`, nearest first, as far as it is read: what the window rule asks of
/// each. Its parent, its first attempt, whether it was replaced, whether that first attempt is marked,
/// and whether it is the user's and has siblings, so that it can have forked off beside one.
///
/// One statement for the whole way, never one per message: a turn walks its chat several times, and
/// each send was slower than the one before.
pub(in crate::data::store) const WINDOW_UP: &str = concat!(
    "WITH RECURSIVE up(parent_id, first, replaced, user) AS (
         SELECT parent_id, COALESCE(resend_of, id), replaced, role = 'user'
         FROM nodes WHERE id = ?1
         UNION ALL SELECT n.parent_id, COALESCE(n.resend_of, n.id), n.replaced, n.role = 'user'
         FROM up JOIN nodes n ON n.id = up.parent_id)
     SELECT parent_id, first, replaced, ",
    marked!("up.first"),
    ", user AND EXISTS(SELECT 1 FROM nodes b WHERE b.parent_id = up.parent_id
                       AND b.resend_of IS NULL AND b.id <> up.first)
     FROM up"
);

/// The way down from the attempt that stands in the place of `?1`, for as long as the window rule has
/// nothing to decide: each message has one child, which is there and not marked, so that one goes on
/// ([`continuation`]). In one statement, as [`WINDOW_UP`].
pub(in crate::data::store) const WINDOW_DOWN: &str = concat!(
    "WITH RECURSIVE line(id) AS (
         SELECT COALESCE((SELECT id FROM nodes WHERE replaced = 0 AND COALESCE(resend_of, id) =
                             (SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1)), ?1)
         UNION ALL
         SELECT CASE WHEN c.replaced THEN COALESCE(
                    (SELECT s.id FROM nodes s
                     WHERE s.replaced = 0 AND COALESCE(s.resend_of, s.id) = +c.id), c.id)
                ELSE c.id END
         FROM line JOIN nodes c ON c.parent_id = line.id
         WHERE c.resend_of IS NULL AND c.deleted_seq IS NULL
           AND NOT EXISTS(SELECT 1 FROM nodes b WHERE b.parent_id = line.id
                          AND b.resend_of IS NULL AND b.id <> c.id)
           AND NOT ",
    marked!("c.id"),
    ")
     SELECT id FROM line"
);

/// See [`Store::window_children`].
fn children(db: &Connection, parent_id: NodeId) -> DbResult<Vec<Child>> {
    db.prepare_cached(WINDOW_CHILDREN)?
        .query_map([parent_id], |r| {
            Ok(Child {
                id: r.get(0)?,
                deleted_seq: r.get(1)?,
                candidate: !r.get::<_, bool>(2)?,
                user: r.get(3)?,
                draft: r.get(4)?,
            })
        })?
        .collect()
}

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
    pub(super) fn window_children(&self, parent_id: NodeId) -> DbResult<Vec<Child>> {
        children(&self.db(), parent_id)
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
        let db = self.db();
        let mut stmt = db.prepare_cached(WINDOW_UP)?;
        let mut up = stmt.query([node_id])?;
        let mut path: Option<WindowPath> = None;
        while let Some(r) = up.next()? {
            let (parent, id): (Option<NodeId>, NodeId) = (r.get(0)?, r.get(1)?);
            let (replaced, marked, has_siblings): (bool, bool, bool) =
                (r.get(2)?, r.get(3)?, r.get(4)?);
            let forked = match parent {
                Some(p) if !marked && has_siblings => forked_off(&children(&db, p)?, id),
                _ => false,
            };
            path = Some(WindowPath {
                head: id,
                stands: !replaced && path.is_none_or(|p| p.stands),
            });
            if is_window_boundary(parent, marked, forked) {
                break;
            }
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
        let db = self.db();
        let mut down = db.prepare_cached(WINDOW_DOWN)?;
        let mut line: Vec<NodeId> = Vec::new();
        let mut next = Some(head);
        while let Some(first) = next {
            for id in down.query_map([first], |r| r.get(0))? {
                line.push(id?);
            }
            let last = line.last().expect("the head at least");
            next = continuation(&children(&db, *last)?);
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
}
