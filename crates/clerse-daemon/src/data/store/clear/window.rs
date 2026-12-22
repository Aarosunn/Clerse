//! The window rule (which messages are one chat or branch) and the walks that apply it.

use super::super::{DbResult, Store};
use clerse_protocol::{Node, NodeId};
use rusqlite::OptionalExtension;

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

/// [`Store::window_children`]'s query: every child of `?1` by its first attempt, deleted ones
/// included, by id. Each window walk runs it once per node, so it must use the
/// `nodes(parent_id)` index.
pub(in crate::data::store) const WINDOW_CHILDREN: &str =
    "SELECT id, deleted_seq, role = 'user', status = 'draft'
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
    pub(super) fn window_children(&self, parent_id: NodeId) -> DbResult<Vec<Child>> {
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
}
