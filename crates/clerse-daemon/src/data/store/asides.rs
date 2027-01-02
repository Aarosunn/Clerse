use super::{
    DbResult, NewAttachment, Store, account_of, attachments, done_on, enum_str, insert_node_on,
    mark_head_on, now_ms, save_node_on, to_json,
};
use clerse_protocol::{
    AccountId, Aside, AsideId, FIRST_ACCOUNT, Node, NodeContent, NodeId, NodeStatus,
    PermissionMode, ProjectId, Role, ViewId,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

const NOT_ERASED: &str = "question <> ''";

const DENY_NOTE_OWED: &str = "aside_id IN (
    SELECT a.id FROM asides a WHERE a.branch_node_id = (SELECT parent_id FROM nodes WHERE id = ?1))
    AND NOT EXISTS (SELECT 1 FROM nodes t WHERE t.id = taken_by AND t.deleted_at IS NULL)";

#[derive(Default)]
pub(crate) struct NewAside<'a> {
    pub question: &'a str,
    pub repos: Option<Vec<String>>,
    pub figure: Option<(ViewId, &'a [NewAttachment])>,
    pub formula: Option<String>,
}

impl Store {
    pub(crate) fn record_internal_aside_cost(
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

    #[cfg(test)]
    pub(crate) fn insert_aside(
        &self,
        project_id: ProjectId,
        node_id: Option<NodeId>,
        fork_node_id: Option<NodeId>,
        question: &str,
    ) -> DbResult<Aside> {
        let asked = NewAside {
            question,
            ..Default::default()
        };
        self.insert_aside_as(None, project_id, node_id, fork_node_id, asked)
    }

    pub(crate) fn insert_aside_as(
        &self,
        account: Option<AccountId>,
        project_id: ProjectId,
        node_id: Option<NodeId>,
        fork_node_id: Option<NodeId>,
        NewAside {
            question,
            repos,
            figure,
            formula,
        }: NewAside,
    ) -> DbResult<Aside> {
        let now = now_ms();
        let (view_id, told) = figure.unzip();
        let mut db = self.db();
        let db = db.transaction()?;
        let content = NodeContent {
            attachments: attachments::insert_on(&db, project_id, told.unwrap_or_default())?,
            repos,
            formula,
            ..Default::default()
        };
        let account_id = match (account, fork_node_id.or(node_id)) {
            (Some(a), _) => a,
            (None, Some(n)) => account_of(&db, n)?,
            (None, None) => FIRST_ACCOUNT,
        };
        db.execute(
            "INSERT INTO asides (project_id, node_id, fork_node_id, status, question, content_json, created_at, updated_at, account_id, view_id)
             VALUES (?1, ?2, ?3, 'streaming', ?4, ?5, ?6, ?6, ?7, ?8)",
            params![
                project_id,
                node_id,
                fork_node_id,
                question,
                to_json(&content),
                now,
                account_id,
                view_id,
            ],
        )?;
        let id = db.last_insert_rowid();
        done_on(&db, &["aside.ask"], &[id])?;
        db.commit()?;
        Ok(Aside {
            id,
            project_id,
            node_id,
            question: question.into(),
            account_id,
            status: NodeStatus::Streaming,
            content,
            created_at: now,
            branch_node_id: None,
            view_id,
        })
    }

    #[cfg(test)]
    pub(crate) fn set_aside_branch(&self, id: AsideId, node: NodeId) -> DbResult<()> {
        set_aside_branch_on(&self.db(), id, node)
    }

    /// The btw's question and answer as a branch under `parent`. It resumes the same transcript, so a
    /// deny note that was told is owed again (ADR 0007).
    pub(crate) fn insert_aside_branch(
        &self,
        a: &Aside,
        parent: NodeId,
        (mut message, attachments): (NodeContent, &[NewAttachment]),
        reply: NodeContent,
        session: String,
        mode: PermissionMode,
    ) -> DbResult<(Node, Node)> {
        let mut db = self.db();
        let tx = db.transaction()?;
        message.attachments = attachments::insert_on(&tx, a.project_id, attachments)?;
        let insert = |parent, role, content| {
            let done = NodeStatus::Done;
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
            "UPDATE deny_notes SET taken_by = NULL WHERE aside_id = ?1",
            [a.id],
        )?;
        set_aside_branch_on(&tx, a.id, message.id)?;
        done_on(&tx, &["aside.branch"], &[message.id, reply.id])?;
        tx.commit()?;
        Ok((message, reply))
    }

    pub(crate) fn set_aside_session(&self, id: AsideId, sid: &str) -> DbResult<()> {
        self.db().execute(
            &format!("UPDATE asides SET claude_session_id = ?2 WHERE id = ?1 AND {NOT_ERASED}"),
            params![id, sid],
        )?;
        Ok(())
    }

    pub(crate) fn set_aside_deny_note(&self, id: AsideId, denied: bool) -> DbResult<()> {
        let sql = match denied {
            true => {
                "INSERT INTO deny_notes (aside_id) VALUES (?1)
                     ON CONFLICT (aside_id) DO UPDATE SET taken_by = NULL"
            }
            false => "DELETE FROM deny_notes WHERE aside_id = ?1",
        };
        self.db().execute(sql, [id])?;
        Ok(())
    }

    pub(crate) fn deny_note_owed(&self, reply: NodeId) -> DbResult<bool> {
        self.db().query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM deny_notes WHERE {DENY_NOTE_OWED})"),
            [reply],
            |r| r.get(0),
        )
    }

    pub(crate) fn take_deny_note(&self, reply: NodeId, user: NodeId) -> DbResult<bool> {
        let n = self.db().execute(
            &format!("UPDATE deny_notes SET taken_by = ?2 WHERE {DENY_NOTE_OWED}"),
            params![reply, user],
        )?;
        Ok(n > 0)
    }

    pub(crate) fn aside_session(&self, id: AsideId) -> DbResult<Option<String>> {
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

    pub(crate) fn aside_fork(&self, id: AsideId) -> DbResult<Option<NodeId>> {
        Ok(self
            .db()
            .query_row("SELECT fork_node_id FROM asides WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .flatten())
    }

    pub(crate) fn aside_deleted(&self, id: AsideId) -> DbResult<bool> {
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

    pub(crate) fn save_aside(&self, a: &Aside) -> DbResult<()> {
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

    fn overlay_aside(&self, mut a: Aside) -> Aside {
        if let Some(late) = self.late().asides.get(&a.id) {
            a.status = late.status;
            a.content = NodeContent {
                attachments: a.content.attachments,
                ..late.content.clone()
            };
        }
        if let Some(text) = self.live_asides().get(&a.id) {
            a.content.text.clone_from(text);
        }
        a
    }

    pub(crate) fn get_aside(&self, id: AsideId) -> DbResult<Option<Aside>> {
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

    pub(crate) fn list_asides(&self, project_id: ProjectId) -> DbResult<Vec<Aside>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "{ASIDE_SELECT} WHERE project_id = ?1 AND deleted_at IS NULL AND status != 'internal' ORDER BY id DESC"
        ))?;
        stmt.query_map([project_id], aside_from_row)?
            .map(|a| a.map(|a| self.overlay_aside(a)))
            .collect()
    }

    pub(crate) fn soft_delete_aside(&self, id: AsideId) -> DbResult<bool> {
        self.in_one(|db| {
            let is_gone = db.execute(
                "UPDATE asides SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL AND status != 'internal'",
                params![id, now_ms()],
            )? > 0;
            if is_gone {
                done_on(db, &["aside.delete"], &[])?;
            }
            Ok(is_gone)
        })
    }

    pub(crate) fn restore_aside(&self, id: AsideId) -> DbResult<bool> {
        self.in_one(|db| {
            done_on(db, &["aside.restore"], &[])?;
            let back = "UPDATE asides SET deleted_at = NULL
                        WHERE id = ?1 AND deleted_at IS NOT NULL AND status != 'internal'";
            Ok(db.execute(back, [id])? > 0)
        })
    }

    pub(crate) fn fail_streaming_asides(&self) -> DbResult<usize> {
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
    created_at, branch_node_id, account_id, view_id FROM asides";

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
        view_id: r.get(9)?,
    })
}

pub(crate) fn without_words(content: &NodeContent) -> NodeContent {
    NodeContent {
        context_tokens: content.context_tokens,
        cost_usd: content.cost_usd,
        session_cost_usd: content.session_cost_usd,
        usage: content.usage,
        model: content.model.clone(),
        finished_at: content.finished_at,
        end: content.end,
        api_status: content.api_status,
        from_session_file: content.from_session_file,
        branch_head: content.branch_head,
        branch_of: content.branch_of,
        detached_from: content.detached_from,
        ..NodeContent::default()
    }
}

pub(super) fn save_aside_on(db: &Connection, a: &Aside) -> DbResult<()> {
    db.execute(
        "UPDATE asides SET status = ?2, updated_at = ?4,
             content_json = CASE WHEN content_json -> '$.attachments' IS NULL
                 THEN json_remove(?3, '$.attachments')
                 ELSE json_set(?3, '$.attachments', content_json -> '$.attachments') END
         WHERE id = ?1",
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

pub(super) fn asked_again_on(db: &Connection, id: AsideId, node: NodeId) -> DbResult<()> {
    set_aside_branch_on(db, id, node)?;
    db.execute("DELETE FROM deny_notes WHERE aside_id = ?1", [id])?;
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
        s.set_aside_deny_note(aside.id, true).unwrap();
        s.set_aside_deny_note(aside.id, false).unwrap();
        assert!(
            !s.take_deny_note(branch_reply, next).unwrap(),
            "cleared: nothing owed"
        );
    }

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
