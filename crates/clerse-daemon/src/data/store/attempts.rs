//! Attempts at one message (ADR 0024). A retry or an edit is a sibling of the message it asks
//! again (`content.resend_of` = the first attempt, always). One of them stands in the message's
//! place, the others are `content.replaced`: the `nodes_standing` index refuses a second one. The
//! first attempt, standing or not, keeps what belongs to the place: the window's mark, mode,
//! `/clear` epoch and title.

use super::{
    DbResult, Store, asides, insert_node_on, mark_head_on, now_ms, reports, save_node_on, shells,
};
use clerse_protocol::{
    AccountId, AgentId, AsideId, Node, NodeContent, NodeId, NodeStatus, PermissionMode, ProjectId,
    Role,
};
use rusqlite::{Connection, OptionalExtension, params};

/// `?1`'s first attempt, itself for a message asked once (and for a reply).
const FIRST_ATTEMPT: &str = "SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1";

/// Every attempt at message `?1`, oldest first.
pub(super) const ATTEMPTS: &str = "SELECT id FROM nodes
    WHERE COALESCE(resend_of, id) = (SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1)
    ORDER BY id";

/// The one of [`ATTEMPTS`] that stands.
pub(super) const STANDING: &str = "SELECT id FROM nodes
    WHERE COALESCE(resend_of, id) = (SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1)
      AND replaced = 0";

/// Marks every attempt at the message whose first attempt is `first` replaced: the first half of
/// putting another one in their place, in the caller's transaction.
pub(super) fn replace_all(db: &Connection, first: NodeId) -> DbResult<()> {
    db.execute(
        "UPDATE nodes SET replaced = 1 WHERE COALESCE(resend_of, id) = ?1 AND replaced = 0",
        [first],
    )?;
    Ok(())
}

pub(super) fn first_attempt(db: &Connection, id: NodeId) -> DbResult<NodeId> {
    let first = db.query_row(FIRST_ATTEMPT, [id], |r| r.get(0)).optional()?;
    Ok(first.unwrap_or(id))
}

/// The reply to `message`, whose turn starts.
fn reply_on(db: &Connection, message: &Node, content: NodeContent) -> DbResult<Node> {
    let (role, runs) = (Role::Assistant, NodeStatus::Streaming);
    let (project, parent) = (message.project_id, Some(message.id));
    insert_node_on(db, None, project, parent, role, runs, content)
}

/// What is stored with a new message, all or nothing.
#[derive(Default)]
pub struct Along<'a> {
    /// The message starts a branch.
    pub starts: Option<NewBranch>,
    /// The agents whose reports it tells.
    pub reports: &'a [AgentId],
}

/// A branch that a turn starts.
#[derive(Clone, Copy)]
pub struct NewBranch {
    pub mode: PermissionMode,
    /// The btw whose question it asks again: linked to it in the same step.
    pub aside: Option<AsideId>,
}

impl Store {
    /// The first attempt at message `id`: `id` itself unless it is a retry or an edit.
    pub fn first_attempt(&self, id: NodeId) -> DbResult<NodeId> {
        first_attempt(&self.db(), id)
    }

    /// Every attempt at message `id`, oldest first (`[id]` for one asked once).
    pub fn attempts(&self, id: NodeId) -> DbResult<Vec<NodeId>> {
        let db = self.db();
        let mut stmt = db.prepare_cached(ATTEMPTS)?;
        stmt.query_map([id], |r| r.get(0))?.collect()
    }

    /// The attempt that stands in message `id`'s place: `id` itself for one asked once.
    pub fn standing(&self, id: NodeId) -> DbResult<NodeId> {
        let standing = (self.db())
            .prepare_cached(STANDING)?
            .query_row([id], |r| r.get(0))
            .optional()?;
        Ok(standing.unwrap_or(id))
    }

    /// A new message (with `resend_of` another attempt at that one, in whose place it stands) and
    /// its reply, whose turn starts: both or none. If it tells how a shell ended (`shell_id`), that one
    /// waits for it no longer.
    pub fn insert_turn(
        &self,
        account: AccountId,
        project_id: ProjectId,
        parent_id: Option<NodeId>,
        message: NodeContent,
        reply: NodeContent,
        along: Along,
    ) -> DbResult<(Node, Node)> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let (user, done) = (Role::User, NodeStatus::Done);
        let message = insert_node_on(
            &tx,
            Some(account),
            project_id,
            parent_id,
            user,
            done,
            message,
        )?;
        if let Some(branch) = along.starts {
            mark_head_on(&tx, message.id, branch.mode)?;
            if let Some(aside) = branch.aside {
                asides::asked_again_on(&tx, aside, message.id)?;
            }
        }
        if let Some(shell) = message.content.shell_id {
            shells::told_on(&tx, shell)?;
        }
        reports::told_on(&tx, along.reports, message.id)?;
        let reply = reply_on(&tx, &message, reply)?;
        tx.commit()?;
        Ok((message, reply))
    }

    /// Draft `id` becomes the sent message that `f` makes of it, with its reply, whose turn starts:
    /// both or none. `None`: there is no such draft (any more): another send had it first.
    pub fn send_draft(
        &self,
        id: NodeId,
        f: impl FnOnce(&mut Node),
        reply: NodeContent,
        reports: &[AgentId],
    ) -> DbResult<Option<(Node, Node)>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let draft = self.node_on(&tx, id).optional()?;
        let Some(mut message) = draft.filter(|n| n.status == NodeStatus::Draft) else {
            return Ok(None);
        };
        f(&mut message);
        save_node_on(&tx, &message)?;
        reports::told_on(&tx, reports, id)?;
        let reply = reply_on(&tx, &message, reply)?;
        tx.commit()?;
        self.live().remove(&id);
        Ok(Some((message, reply)))
    }

    /// Put attempt `id` in its message's place. The nodes that changed: the one it replaces, then
    /// itself; none when it already stood there.
    pub fn stand(&self, id: NodeId) -> DbResult<Vec<Node>> {
        let before = self.standing(id)?;
        if before == id {
            return Ok(vec![]);
        }
        {
            let mut db = self.db();
            let tx = db.transaction()?;
            let first = first_attempt(&tx, id)?;
            replace_all(&tx, first)?;
            tx.execute(
                "UPDATE nodes SET replaced = 0, updated_at = ?2 WHERE id = ?1",
                params![id, now_ms()],
            )?;
            tx.commit()?;
        }
        let nodes = [self.get_node(before)?, self.get_node(id)?];
        Ok(nodes.into_iter().flatten().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{NodeContent, NodeStatus, Role};

    fn store() -> (tempfile::TempDir, Store, i64) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("attempts.db")).unwrap();
        let project = store.add_project("/a", "a").unwrap().id;
        (dir, store, project)
    }

    fn add(s: &Store, p: i64, parent: Option<NodeId>, resend_of: Option<NodeId>) -> Node {
        let role = match parent {
            Some(id) if s.get_node(id).unwrap().unwrap().role == Role::User => Role::Assistant,
            _ => Role::User,
        };
        let content = NodeContent {
            resend_of,
            ..Default::default()
        };
        s.insert_node(p, parent, role, NodeStatus::Done, content)
            .unwrap()
    }

    fn line(s: &Store, head: NodeId) -> Vec<NodeId> {
        s.window_line(head).unwrap().iter().map(|n| n.id).collect()
    }

    #[test]
    fn a_retry_takes_the_messages_place_and_undo_brings_the_old_turn_back() {
        let (_dir, s, p) = store();
        let (r, a) = (add(&s, p, None, None).id, add(&s, p, Some(1), None).id);
        let (u, ua) = (add(&s, p, Some(a), None).id, add(&s, p, Some(3), None).id);
        let (v, va) = (add(&s, p, Some(ua), None).id, add(&s, p, Some(5), None).id);
        assert_eq!(line(&s, r), [r, a, u, ua, v, va]);

        // Retry u, then edit the retry: both name the first attempt, only the last one stands.
        let t = add(&s, p, Some(a), Some(u));
        let ta = add(&s, p, Some(t.id), None).id;
        let e = add(&s, p, Some(a), Some(t.id));
        assert_eq!(
            (t.content.resend_of, e.content.resend_of),
            (Some(u), Some(u))
        );
        assert_eq!(s.attempts(t.id).unwrap(), [u, t.id, e.id]);
        assert_eq!(s.standing(u).unwrap(), e.id);
        assert_eq!(line(&s, r), [r, a, e.id]);
        assert_eq!(s.window_head(va).unwrap(), Some(r), "still in its window");
        assert!(!s.window_path(va).unwrap().unwrap().stands);

        // Undo twice, redo once; the nodes that changed come back, the one that left first.
        let ids = |ns: Vec<Node>| -> Vec<(NodeId, bool)> {
            ns.iter().map(|n| (n.id, n.content.replaced)).collect()
        };
        assert_eq!(ids(s.stand(t.id).unwrap()), [(e.id, true), (t.id, false)]);
        assert_eq!(line(&s, r), [r, a, t.id, ta]);
        assert_eq!(ids(s.stand(u).unwrap()), [(t.id, true), (u, false)]);
        assert_eq!(line(&s, r), [r, a, u, ua, v, va], "with all that followed");
        assert_eq!(s.stand(u).unwrap(), [], "it stands already");
        // A row's column is the truth, not what is saved with its content.
        let mut old = s.get_node(t.id).unwrap().unwrap();
        old.content.replaced = false;
        s.save_node(&old).unwrap();
        assert!(s.get_node(t.id).unwrap().unwrap().content.replaced);
    }

    #[test]
    fn the_database_refuses_two_standing_attempts() {
        let (_dir, s, p) = store();
        let r = add(&s, p, None, None).id;
        let t = add(&s, p, None, Some(r)).id;
        assert_eq!(line(&s, r), [t]);
        let both = s.db().execute("UPDATE nodes SET replaced = 0", []);
        assert!(both.is_err(), "{both:?}");
        // Deleting a message deletes every attempt at it, and restoring brings them all back.
        assert!(s.soft_delete_node(t).unwrap());
        assert!(s.is_hidden(r).unwrap());
        assert!(s.restore_node(r).unwrap());
        assert_eq!(s.list_visible_nodes(p).unwrap().len(), 2);
    }
}
