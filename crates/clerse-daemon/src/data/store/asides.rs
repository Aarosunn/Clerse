//! The `asides` table: the btws, and the cost rows of internal one-shot ones.

use super::{
    DbResult, Store, account_of, enum_str, insert_node_on, mark_head_on, now_ms, save_node_on,
    to_json,
};
use clerse_protocol::{
    AccountId, Aside, AsideId, FIRST_ACCOUNT, Node, NodeContent, NodeId, NodeStatus,
    PermissionMode, ProjectId, Role,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

/// Btw `a` owes the turn continuing from reply `?1` the deny note: `?1` hangs off `a`'s branch,
/// and the note is pending, or was taken by a user node that is deleted or gone.
const DENY_NOTE_OWED: &str = "a.branch_node_id = (SELECT parent_id FROM nodes WHERE id = ?1)
    AND (a.deny_note = 1
      OR (a.deny_note = 2 AND NOT EXISTS (
            SELECT 1 FROM nodes t WHERE t.id = a.deny_note_node AND t.deleted_at IS NULL)))";

impl Store {
    // ---------- asides ----------

    /// Record cost and token usage of an internal one-shot aside (e.g. `chat.describe`, ADR 0014).
    /// Stored in `asides` with `status = 'internal'` so `usage.cost` counts it alongside btws
    /// while `list_asides` / `get_aside` / `aside.*` never expose it in btw history.
    pub fn record_internal_aside_cost(
        &self,
        project_id: ProjectId,
        node_id: NodeId,
        account_id: AccountId,
        fork_node_id: Option<NodeId>,
        content: &NodeContent,
    ) -> DbResult<AsideId> {
        let now = now_ms();
        let db = self.db();
        db.execute(
            "INSERT INTO asides (project_id, node_id, fork_node_id, status, question, content_json, created_at, updated_at, account_id)
             VALUES (?1, ?2, ?3, 'internal', '', ?4, ?5, ?5, ?6)",
            params![project_id, node_id, fork_node_id, to_json(content), now, account_id],
        )?;
        Ok(db.last_insert_rowid())
    }

    /// A new btw, on the account of `fork_node_id`, else of `node_id`.
    #[cfg(test)]
    pub fn insert_aside(
        &self,
        project_id: ProjectId,
        node_id: Option<NodeId>,
        fork_node_id: Option<NodeId>,
        question: &str,
    ) -> DbResult<Aside> {
        self.insert_aside_as(None, project_id, node_id, fork_node_id, question)
    }

    /// The same on `account`. `fork_node_id`: the reply its branch will hang under.
    pub fn insert_aside_as(
        &self,
        account: Option<AccountId>,
        project_id: ProjectId,
        node_id: Option<NodeId>,
        fork_node_id: Option<NodeId>,
        question: &str,
    ) -> DbResult<Aside> {
        let now = now_ms();
        let content = NodeContent::default();
        let db = self.db();
        let account_id = match (account, fork_node_id.or(node_id)) {
            (Some(a), _) => a,
            (None, Some(n)) => account_of(&db, n)?,
            (None, None) => FIRST_ACCOUNT,
        };
        db.execute(
            "INSERT INTO asides (project_id, node_id, fork_node_id, status, question, content_json, created_at, updated_at, account_id)
             VALUES (?1, ?2, ?3, 'streaming', ?4, ?5, ?6, ?6, ?7)",
            params![project_id, node_id, fork_node_id, question, to_json(&content), now, account_id],
        )?;
        Ok(Aside {
            id: db.last_insert_rowid(),
            project_id,
            node_id,
            question: question.into(),
            account_id,
            status: NodeStatus::Streaming,
            content,
            created_at: now,
            branch_node_id: None,
        })
    }

    #[cfg(test)]
    pub fn set_aside_branch(&self, id: AsideId, node: NodeId) -> DbResult<()> {
        set_aside_branch_on(&self.db(), id, node)
    }

    /// The branch made of btw `a`, in `mode` under `parent`: its question as `message`, and as the
    /// answer `reply` with the btw's `session`. All of it or nothing, the btw's link to it too. A
    /// deny note that was already taken is owed again: the same transcript, denials included, is
    /// resumed afresh.
    pub fn insert_aside_branch(
        &self,
        a: &Aside,
        parent: NodeId,
        message: NodeContent,
        reply: NodeContent,
        session: String,
        mode: PermissionMode,
    ) -> DbResult<(Node, Node)> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let insert = |parent, role, content| {
            let done = NodeStatus::Done;
            // Its session is that account's, whoever's the reply above it is.
            let account = Some(a.account_id);
            insert_node_on(
                &tx,
                account,
                a.project_id,
                Some(parent),
                role,
                done,
                content,
            )
        };
        let message = insert(parent, Role::User, message)?;
        mark_head_on(&tx, message.id, mode)?;
        let mut reply = insert(message.id, Role::Assistant, reply)?;
        reply.claude_session_id = Some(session);
        save_node_on(&tx, &reply)?;
        tx.execute(
            "UPDATE asides SET deny_note = 1 WHERE id = ?1 AND deny_note = 2",
            [a.id],
        )?;
        set_aside_branch_on(&tx, a.id, message.id)?;
        tx.commit()?;
        Ok((message, reply))
    }

    /// The btw's own session (from its init), for `aside.branch`.
    pub fn set_aside_session(&self, id: AsideId, sid: &str) -> DbResult<()> {
        self.db().execute(
            "UPDATE asides SET claude_session_id = ?2 WHERE id = ?1",
            params![id, sid],
        )?;
        Ok(())
    }

    /// Records whether the btw had tool calls denied (migration 0022's `deny_note`:
    /// 0 = no denials, 1 = its current branch owes the note, 2 = that branch's first turn took it).
    pub fn set_aside_deny_note(&self, id: AsideId, denied: bool) -> DbResult<()> {
        self.db().execute(
            "UPDATE asides SET deny_note = ?2 WHERE id = ?1",
            params![id, i64::from(denied)],
        )?;
        Ok(())
    }

    /// True when a turn continuing from `reply` owes the deny note: `reply` is the reply of a btw
    /// branch whose btw had tool calls denied, and no live turn has taken the note (never, or the
    /// user node that took it was deleted since: migration 0026). Reads only; the turn takes it
    /// with [`Store::take_deny_note`] once its user node exists.
    pub fn deny_note_owed(&self, reply: NodeId) -> DbResult<bool> {
        self.db().query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM asides a WHERE {DENY_NOTE_OWED})"),
            [reply],
            |r| r.get(0),
        )
    }

    /// The turn of user node `user`, continuing from `reply`, carried the deny note
    /// ([`Store::deny_note_owed`]): it is taken, by `user`. False when nothing was owed.
    pub fn take_deny_note(&self, reply: NodeId, user: NodeId) -> DbResult<bool> {
        let n = self.db().execute(
            &format!(
                "UPDATE asides AS a SET deny_note = 2, deny_note_node = ?2 WHERE {DENY_NOTE_OWED}"
            ),
            params![reply, user],
        )?;
        Ok(n > 0)
    }

    pub fn aside_session(&self, id: AsideId) -> DbResult<Option<String>> {
        Ok(self
            .db()
            .query_row(
                "SELECT claude_session_id FROM asides WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
    }

    /// The last finished reply when the btw was asked: `aside.branch` hangs there.
    pub fn aside_fork(&self, id: AsideId) -> DbResult<Option<NodeId>> {
        Ok(self
            .db()
            .query_row("SELECT fork_node_id FROM asides WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .flatten())
    }

    /// True when the btw is soft-deleted (`get_aside` still returns it, for restore).
    pub fn aside_deleted(&self, id: AsideId) -> DbResult<bool> {
        Ok(self
            .db()
            .query_row(
                "SELECT deleted_at IS NOT NULL FROM asides WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(false))
    }

    /// Writes the mutable fields (status, content) of `a`. If that fails it is kept in memory and
    /// written with the next save that works, like a node.
    pub fn save_aside(&self, a: &Aside) -> DbResult<()> {
        let db = self.db();
        let saved = save_aside_on(&db, a);
        self.live_asides().remove(&a.id);
        if saved.is_ok() {
            self.late().asides.remove(&a.id);
            self.save_late(&db);
        } else {
            self.late().asides.insert(a.id, a.clone());
        }
        saved
    }

    /// `a` as it should have been saved last, with the text since. Call with `conn` held.
    fn overlay_aside(&self, mut a: Aside) -> Aside {
        if let Some(late) = self.late().asides.get(&a.id) {
            a.status = late.status;
            a.content.clone_from(&late.content);
        }
        if let Some(text) = self.live_asides().get(&a.id) {
            a.content.text.clone_from(text);
        }
        a
    }

    pub fn get_aside(&self, id: AsideId) -> DbResult<Option<Aside>> {
        let db = self.db();
        let a = db
            .query_row(
                &format!("{ASIDE_SELECT} WHERE id = ?1 AND status != 'internal'"),
                [id],
                aside_from_row,
            )
            .optional()?;
        Ok(a.map(|a| self.overlay_aside(a)))
    }

    /// Newest first, deleted and internal ones left out.
    pub fn list_asides(&self, project_id: ProjectId) -> DbResult<Vec<Aside>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "{ASIDE_SELECT} WHERE project_id = ?1 AND deleted_at IS NULL AND status != 'internal' ORDER BY id DESC"
        ))?;
        stmt.query_map([project_id], aside_from_row)?
            .map(|a| a.map(|a| self.overlay_aside(a)))
            .collect()
    }

    /// Stamps `deleted_at`; false when it already was.
    pub fn soft_delete_aside(&self, id: AsideId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE asides SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL AND status != 'internal'",
            params![id, now_ms()],
        )? > 0)
    }

    pub fn restore_aside(&self, id: AsideId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE asides SET deleted_at = NULL WHERE id = ?1 AND deleted_at IS NOT NULL AND status != 'internal'",
            [id],
        )? > 0)
    }

    /// Startup recovery, like nodes: an aside still `streaming` lost its process with the daemon.
    pub fn fail_streaming_asides(&self) -> DbResult<usize> {
        let stuck: Vec<Aside> = {
            let db = self.db();
            let mut stmt = db.prepare(&format!("{ASIDE_SELECT} WHERE status = 'streaming'"))?;
            stmt.query_map([], aside_from_row)?
                .collect::<DbResult<_>>()?
        };
        for mut a in stuck.iter().cloned() {
            a.status = NodeStatus::Error;
            a.content.error = Some("daemon restarted mid-answer".into());
            a.content.end = Some(clerse_protocol::EndReason::DaemonRestarted);
            self.save_aside(&a)?;
        }
        Ok(stuck.len())
    }
}

pub(super) const ASIDE_SELECT: &str =
    "SELECT id, project_id, node_id, status, question, content_json,
    created_at, branch_node_id, account_id FROM asides";

pub(super) fn aside_from_row(r: &Row) -> DbResult<Aside> {
    let bad = |i: usize, e: serde_json::Error| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
    };
    let status: String = r.get(3)?;
    let content: String = r.get(5)?;
    Ok(Aside {
        id: r.get(0)?,
        project_id: r.get(1)?,
        node_id: r.get(2)?,
        status: serde_json::from_value(Value::String(status)).map_err(|e| bad(3, e))?,
        question: r.get(4)?,
        account_id: r.get(8)?,
        content: serde_json::from_str(&content).map_err(|e| bad(5, e))?,
        created_at: r.get(6)?,
        branch_node_id: r.get(7)?,
    })
}

pub(super) fn save_aside_on(db: &Connection, a: &Aside) -> DbResult<()> {
    db.execute(
        "UPDATE asides SET status = ?2, content_json = ?3, updated_at = ?4 WHERE id = ?1",
        params![a.id, enum_str(&a.status), to_json(&a.content), now_ms()],
    )?;
    Ok(())
}

fn set_aside_branch_on(db: &Connection, id: AsideId, node: NodeId) -> DbResult<()> {
    db.execute(
        "UPDATE asides SET branch_node_id = ?2 WHERE id = ?1",
        params![id, node],
    )?;
    Ok(())
}

/// The branch that begins with `node` asks the question of btw `id` again. What was denied in the btw is
/// not in it, so it owes no note of that.
pub(super) fn asked_again_on(db: &Connection, id: AsideId, node: NodeId) -> DbResult<()> {
    set_aside_branch_on(db, id, node)?;
    db.execute("UPDATE asides SET deny_note = 0 WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_btw_branch_owes_the_deny_note_once() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("fresh.db")).unwrap();
        let p = s.add_project("/p", "p").unwrap();
        let node = |parent, role| {
            s.insert_node(p.id, parent, role, NodeStatus::Done, NodeContent::default())
                .unwrap()
                .id
        };
        let root = node(None, Role::User);
        let reply = node(Some(root), Role::Assistant);
        let branch = node(Some(reply), Role::User);
        let branch_reply = node(Some(branch), Role::Assistant);
        let aside = s.insert_aside(p.id, Some(reply), None, "q").unwrap();
        s.set_aside_branch(aside.id, branch).unwrap();
        let next = node(Some(branch_reply), Role::User);
        assert!(
            !s.take_deny_note(branch_reply, next).unwrap(),
            "no denials: no note"
        );
        s.set_aside_deny_note(aside.id, true).unwrap();
        assert!(
            !s.take_deny_note(reply, next).unwrap(),
            "only the branch's own reply takes it"
        );
        assert!(s.deny_note_owed(branch_reply).unwrap());
        assert!(
            s.deny_note_owed(branch_reply).unwrap(),
            "reading takes nothing"
        );
        assert!(s.take_deny_note(branch_reply, next).unwrap());
        assert!(!s.take_deny_note(branch_reply, next).unwrap(), "sent once");
        // A restarted btw with no denials, or `aside.branch` re-asking instead of resuming,
        // clears a pending note.
        s.set_aside_deny_note(aside.id, true).unwrap();
        s.set_aside_deny_note(aside.id, false).unwrap();
        assert!(
            !s.take_deny_note(branch_reply, next).unwrap(),
            "cleared: nothing owed"
        );
    }

    /// R-F2d: the note is owed again while the user node that took it is deleted, and taken again
    /// by a restore.
    #[test]
    fn a_deny_note_whose_turn_is_deleted_is_owed_again() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("c.db")).unwrap();
        let p = s.add_project("/p", "p").unwrap();
        let node = |parent, role| {
            s.insert_node(p.id, parent, role, NodeStatus::Done, NodeContent::default())
                .unwrap()
                .id
        };
        let root = node(None, Role::User);
        let reply = node(Some(root), Role::Assistant);
        let branch = node(Some(reply), Role::User);
        let branch_reply = node(Some(branch), Role::Assistant);
        let aside = s.insert_aside(p.id, Some(reply), None, "q").unwrap();
        s.set_aside_branch(aside.id, branch).unwrap();
        s.set_aside_deny_note(aside.id, true).unwrap();
        let first = node(Some(branch_reply), Role::User);
        assert!(s.take_deny_note(branch_reply, first).unwrap());
        assert!(!s.deny_note_owed(branch_reply).unwrap());
        s.soft_delete_node(first).unwrap();
        assert!(
            s.deny_note_owed(branch_reply).unwrap(),
            "its turn was deleted"
        );
        s.restore_node(first).unwrap();
        assert!(!s.deny_note_owed(branch_reply).unwrap(), "restored: taken");
    }
}
