//! Attempts at one message: ADR 0024.

use super::{
    DbResult, NewAttachment, Store, asides, attachments, done_on, insert_node_on, mark_head_on,
    messages, now_ms, reports, repos, save_node_on, saved_prompts, shells,
};
use clerse_protocol::{
    AccountId, AgentId, AsideId, MessageId, Node, NodeContent, NodeId, NodeStatus, PermissionMode,
    ProjectId, Role, SavedPromptId,
};
use rusqlite::{Connection, OptionalExtension, params};

const FIRST_ATTEMPT: &str = "SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1";

pub(super) const ATTEMPTS: &str = "SELECT id FROM nodes
    WHERE COALESCE(resend_of, id) = (SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1)
    ORDER BY id";

pub(super) fn attempts_on(db: &Connection, id: NodeId) -> DbResult<Vec<NodeId>> {
    db.prepare_cached(ATTEMPTS)?
        .query_map([id], |r| r.get(0))?
        .collect()
}

pub(super) const STANDING: &str = "SELECT id FROM nodes
    WHERE COALESCE(resend_of, id) = (SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1)
      AND replaced = 0";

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

fn stand_on(db: &Connection, id: NodeId) -> DbResult<()> {
    replace_all(db, first_attempt(db, id)?)?;
    db.execute(
        "UPDATE nodes SET replaced = 0, updated_at = ?2 WHERE id = ?1",
        params![id, now_ms()],
    )?;
    Ok(())
}

fn reply_on(db: &Connection, message: &Node, content: NodeContent) -> DbResult<Node> {
    let (role, runs) = (Role::Assistant, NodeStatus::Streaming);
    let (project, parent) = (message.project_id, Some(message.id));
    insert_node_on(db, None, project, parent, role, runs, content)
}

#[derive(Default)]
pub(crate) struct Along<'a> {
    pub starts: Option<NewBranch>,
    pub reports: &'a [AgentId],
    pub attach: &'a [NewAttachment],
    pub sent: Option<SavedPromptId>,
    pub taken: Option<&'a messages::Taken>,
    pub notes: &'a [MessageId],
    pub uses_up: Option<NodeId>,
    pub ends_bypass: Option<NodeId>,
}

impl Along<'_> {
    fn store_on(&self, db: &Connection, message: NodeId) -> DbResult<()> {
        if let Some(branch) = self.starts {
            mark_head_on(db, message, branch.mode)?;
            if let Some(aside) = branch.aside {
                asides::asked_again_on(db, aside, message)?;
            }
        }
        reports::told_on(db, self.reports, message)?;
        if let Some(sent) = self.sent {
            saved_prompts::delete_on(db, sent)?;
        }
        if let Some(taken) = self.taken {
            messages::take_on(db, taken, message)?;
        }
        for &note in self.notes {
            messages::send_on(db, note, message)?;
        }
        if let Some(reply) = self.uses_up {
            use_up_session_on(db, reply)?;
        }
        if let Some(head) = self.ends_bypass {
            mark_head_on(db, head, PermissionMode::Auto)?;
        }
        Ok(())
    }
}

fn use_up_session_on(db: &Connection, reply: NodeId) -> DbResult<()> {
    let sql = "UPDATE nodes SET last_message_uuid = NULL WHERE id = ?1";
    db.execute(sql, [reply])?;
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) struct NewBranch {
    pub mode: PermissionMode,
    pub aside: Option<AsideId>,
}

impl Store {
    pub(crate) fn first_attempt(&self, id: NodeId) -> DbResult<NodeId> {
        first_attempt(&self.db(), id)
    }

    pub(crate) fn attempts(&self, id: NodeId) -> DbResult<Vec<NodeId>> {
        attempts_on(&self.db(), id)
    }

    pub(crate) fn standing(&self, id: NodeId) -> DbResult<NodeId> {
        let standing = (self.db())
            .prepare_cached(STANDING)?
            .query_row([id], |r| r.get(0))
            .optional()?;
        Ok(standing.unwrap_or(id))
    }

    pub(crate) fn insert_turn(
        &self,
        account: AccountId,
        project_id: ProjectId,
        parent_id: Option<NodeId>,
        mut message: NodeContent,
        reply: NodeContent,
        along: Along,
    ) -> DbResult<(Node, Node)> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let (user, done) = (Role::User, NodeStatus::Done);
        let new = attachments::insert_on(&tx, project_id, along.attach)?;
        message.attachments.extend(new);
        message.repos = repos::sent_with(&tx, parent_id, &message)?;
        let message = insert_node_on(
            &tx,
            Some(account),
            project_id,
            parent_id,
            user,
            done,
            message,
        )?;
        if let Some(shell) = message.content.shell_id {
            shells::told_on(&tx, shell)?;
        }
        along.store_on(&tx, message.id)?;
        let reply = reply_on(&tx, &message, reply)?;
        let asked_by = ["turn.send", "turn.resend", "inbox.send", "aside.branch"];
        done_on(&tx, &asked_by, &[message.id, reply.id])?;
        tx.commit()?;
        self.to_disk.notify_one();
        Ok((message, reply))
    }

    pub(crate) fn send_draft(
        &self,
        id: NodeId,
        f: impl FnOnce(&mut Node),
        reply: NodeContent,
        along: Along,
    ) -> DbResult<Option<(Node, Node)>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let draft = self.node_on(&tx, id).optional()?;
        let Some(mut message) = draft.filter(|n| n.status == NodeStatus::Draft) else {
            return Ok(None);
        };
        f(&mut message);
        let new = attachments::insert_on(&tx, message.project_id, along.attach)?;
        message.content.attachments.extend(new);
        save_node_on(&tx, &message)?;
        along.store_on(&tx, id)?;
        let reply = reply_on(&tx, &message, reply)?;
        done_on(&tx, &["turn.send", "inbox.send"], &[message.id, reply.id])?;
        tx.commit()?;
        self.to_disk.notify_one();
        self.live().remove(&id);
        Ok(Some((message, reply)))
    }

    pub(crate) fn stand(&self, id: NodeId) -> DbResult<Vec<Node>> {
        let before = self.standing(id)?;
        if before == id {
            return Ok(vec![]);
        }
        {
            let mut db = self.db();
            let tx = db.transaction()?;
            stand_on(&tx, id)?;
            done_on(&tx, &["turn.restore"], &[])?;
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

        let ids = |ns: Vec<Node>| -> Vec<(NodeId, bool)> {
            ns.iter().map(|n| (n.id, n.content.replaced)).collect()
        };
        assert_eq!(ids(s.stand(t.id).unwrap()), [(e.id, true), (t.id, false)]);
        assert_eq!(line(&s, r), [r, a, t.id, ta]);
        assert_eq!(ids(s.stand(u).unwrap()), [(t.id, true), (u, false)]);
        assert_eq!(line(&s, r), [r, a, u, ua, v, va], "with all that followed");
        assert_eq!(s.stand(u).unwrap(), [], "it stands already");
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
        assert!(s.soft_delete_node(t).unwrap());
        assert!(s.is_hidden(r).unwrap());
        assert!(s.restore_node(r).unwrap());
        assert_eq!(s.list_visible_nodes(p).unwrap().len(), 2);
    }
}
