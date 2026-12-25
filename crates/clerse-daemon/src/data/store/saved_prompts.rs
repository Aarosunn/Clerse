use super::{DbResult, NewAttachment, Store, attachments, enum_from_row, is_hidden_db, now_ms};
use clerse_protocol::{AttachmentRef, NodeId, ProjectId, SavedPrompt, SavedPromptId};
use rusqlite::{Connection, OptionalExtension, params};

impl Store {
    pub(crate) fn windows_with_saved_prompts(&self, project: ProjectId) -> DbResult<Vec<NodeId>> {
        let db = self.db();
        let heads: Vec<NodeId> = db
            .prepare(
                "SELECT DISTINCT p.window_head
                 FROM saved_prompts p JOIN nodes n ON n.id = p.window_head
                 WHERE n.project_id = ?1 AND p.deleted_at IS NULL ORDER BY p.window_head",
            )?
            .query_map([project], |r| r.get(0))?
            .collect::<DbResult<_>>()?;
        let mut visible = vec![];
        for head in heads {
            if !is_hidden_db(&db, head)? {
                visible.push(head);
            }
        }
        Ok(visible)
    }

    pub(crate) fn saved_prompts(&self, head: NodeId) -> DbResult<Vec<SavedPrompt>> {
        saved_prompts_on(&self.db(), head)
    }

    fn change_window<T>(
        &self,
        head: NodeId,
        change: impl FnOnce(&Connection) -> DbResult<T>,
    ) -> DbResult<(T, Vec<SavedPrompt>)> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let made = change(&tx)?;
        let prompts = saved_prompts_on(&tx, head)?;
        tx.commit()?;
        self.to_disk.notify_one();
        Ok((made, prompts))
    }

    pub(crate) fn window_of_saved_prompt(&self, id: SavedPromptId) -> DbResult<Option<NodeId>> {
        self.db()
            .query_row(
                "SELECT window_head FROM saved_prompts WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
    }

    pub(crate) fn add_saved_prompt(
        &self,
        head: NodeId,
        text: &str,
        attach: &[NewAttachment],
    ) -> DbResult<(SavedPromptId, Vec<SavedPrompt>)> {
        self.change_window(head, |db| {
            db.execute(
                "INSERT INTO saved_prompts (window_head, sort_order, created_at, updated_at, text)
                 SELECT ?1, COALESCE(MAX(sort_order) + 1, 0), ?2, ?2, ?3
                 FROM saved_prompts WHERE window_head = ?1",
                params![head, now_ms(), text],
            )?;
            let id = db.last_insert_rowid();
            attach_on(db, id, attach)?;
            Ok(id)
        })
    }

    pub(crate) fn edit_saved_prompt(
        &self,
        head: NodeId,
        id: SavedPromptId,
        text: Option<&str>,
        attach: Option<&[NewAttachment]>,
    ) -> DbResult<Vec<SavedPrompt>> {
        let ((), prompts) = self.change_window(head, |db| {
            db.execute(
                "UPDATE saved_prompts SET text = COALESCE(?2, text), version = version + 1,
                        updated_at = ?3 WHERE id = ?1",
                params![id, text, now_ms()],
            )?;
            if let Some(attach) = attach {
                detach_on(db, id)?;
                attach_on(db, id, attach)?;
            }
            Ok(())
        })?;
        Ok(prompts)
    }

    pub(crate) fn move_saved_prompt(
        &self,
        head: NodeId,
        id: SavedPromptId,
        to_place_of: SavedPromptId,
    ) -> DbResult<Vec<SavedPrompt>> {
        let ((), prompts) = self.change_window(head, |db| {
            let place = |id: SavedPromptId| -> DbResult<i64> {
                let place = "SELECT sort_order FROM saved_prompts WHERE id = ?1";
                db.query_row(place, [id], |r| r.get(0))
            };
            let (from, to) = (place(id)?, place(to_place_of)?);
            let shift = if to < from { 1 } else { -1 };
            db.execute(
                "UPDATE saved_prompts SET sort_order = iif(id = ?1, ?2, sort_order + ?3)
                 WHERE window_head = ?4 AND sort_order BETWEEN ?5 AND ?6",
                params![id, to, shift, head, from.min(to), from.max(to)],
            )?;
            Ok(())
        })?;
        Ok(prompts)
    }

    pub(crate) fn set_saved_prompt_removed(
        &self,
        head: NodeId,
        id: SavedPromptId,
        removed_at: Option<i64>,
    ) -> DbResult<Vec<SavedPrompt>> {
        let set = "UPDATE saved_prompts SET deleted_at = ?2 WHERE id = ?1";
        let (_, prompts) =
            self.change_window(head, |db| db.execute(set, params![id, removed_at]))?;
        Ok(prompts)
    }
}

fn saved_prompts_on(db: &Connection, head: NodeId) -> DbResult<Vec<SavedPrompt>> {
    let mut stmt = db.prepare_cached(
        "SELECT id, version, created_at, updated_at, text FROM saved_prompts
         WHERE window_head = ?1 AND deleted_at IS NULL ORDER BY sort_order",
    )?;
    let mut rows = stmt.query([head])?;
    let mut prompts = vec![];
    while let Some(r) = rows.next()? {
        let id = r.get(0)?;
        prompts.push(SavedPrompt {
            id,
            node_id: head,
            position: prompts.len() as u32,
            version: r.get(1)?,
            text: r.get(4)?,
            attachments: attached(db, id)?,
            created_at: r.get(2)?,
            updated_at: r.get(3)?,
        });
    }
    Ok(prompts)
}

fn attach_on(db: &Connection, id: SavedPromptId, new: &[NewAttachment]) -> DbResult<()> {
    let project = db.query_row(
        "SELECT n.project_id FROM saved_prompts p JOIN nodes n ON n.id = p.window_head
         WHERE p.id = ?1",
        [id],
        |r| r.get(0),
    )?;
    for stored in attachments::insert_on(db, project, new)? {
        db.execute(
            "INSERT INTO saved_prompt_attachments (attachment_id, saved_prompt_id) VALUES (?1, ?2)",
            [stored.id, id],
        )?;
    }
    Ok(())
}

fn detach_on(db: &Connection, id: SavedPromptId) -> DbResult<()> {
    for old in attached(db, id)? {
        db.execute("DELETE FROM attachments WHERE id = ?1", [old.id])?;
    }
    Ok(())
}

pub(super) fn delete_on(db: &Connection, id: SavedPromptId) -> DbResult<()> {
    detach_on(db, id)?;
    db.execute("DELETE FROM saved_prompts WHERE id = ?1", [id])?;
    Ok(())
}

fn attached(db: &Connection, id: SavedPromptId) -> DbResult<Vec<AttachmentRef>> {
    db.prepare_cached(
        "SELECT a.id, a.kind, a.name, a.media_type, a.size
         FROM saved_prompt_attachments s JOIN attachments a ON a.id = s.attachment_id
         WHERE s.saved_prompt_id = ?1 ORDER BY a.id",
    )?
    .query_map([id], |r| {
        Ok(AttachmentRef {
            id: r.get(0)?,
            kind: enum_from_row(r, 1)?,
            name: r.get(2)?,
            media_type: r.get(3)?,
            size: r.get::<_, i64>(4)? as u64,
            view_id: None,
        })
    })?
    .collect()
}
