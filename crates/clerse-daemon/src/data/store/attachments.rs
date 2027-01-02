use super::{DbResult, Store, enum_from_row, enum_str, now_ms, to_json};
use clerse_protocol::{
    Attachment, AttachmentId, AttachmentInput, AttachmentRef, NodeId, ProjectId, ViewId,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::HashMap;

pub(crate) struct NewAttachment {
    pub input: AttachmentInput,
    pub size: u64,
    pub view: Option<ViewId>,
}

pub(super) fn insert_on(
    db: &Connection,
    project_id: ProjectId,
    new: &[NewAttachment],
) -> DbResult<Vec<AttachmentRef>> {
    let mut stmt = db.prepare_cached(
        "INSERT INTO attachments (project_id, kind, name, media_type, size, data, created_at, view_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    let insert = |new: &NewAttachment| {
        let a = &new.input;
        let id = stmt.insert(params![
            project_id,
            enum_str(&a.kind),
            a.name,
            a.media_type,
            new.size as i64,
            a.data,
            now_ms(),
            new.view
        ])?;
        Ok(AttachmentRef {
            id,
            kind: a.kind,
            name: a.name.clone(),
            media_type: a.media_type.clone(),
            size: new.size,
            view_id: new.view,
        })
    };
    new.iter().map(insert).collect()
}

pub(super) fn linked_on(db: &Connection, select: &str, id: i64) -> DbResult<Vec<AttachmentRef>> {
    db.prepare_cached(select)?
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

#[derive(Clone, Copy)]
pub(crate) enum PictureOf {
    View(ViewId),
    Attachment(AttachmentId),
}

/// Of a picture in base64.
pub(crate) struct PicturePart {
    pub in_all: u64,
    pub padding: u64,
    pub text: String,
}

impl Store {
    pub(crate) fn picture_part(
        &self,
        of: PictureOf,
        from: u64,
        most: u64,
    ) -> DbResult<Option<PicturePart>> {
        let (data, id) = match of {
            PictureOf::View(id) => (
                "SELECT item_json ->> '$.data' AS data FROM views
                 WHERE id = ?1 AND deleted_at IS NULL",
                id,
            ),
            PictureOf::Attachment(id) => (
                "SELECT data FROM attachments WHERE id = ?1 AND kind = 'image'",
                id,
            ),
        };
        let part = format!(
            "WITH picture AS MATERIALIZED ({data})
             SELECT length(data), substr(data, -2), substr(data, ?2 + 1, ?3) FROM picture
             WHERE data IS NOT NULL"
        );
        (self.snapshot()?.db)
            .query_row(&part, params![id, from as i64, most as i64], |r| {
                Ok(PicturePart {
                    in_all: r.get::<_, i64>(0)? as u64,
                    padding: r.get::<_, String>(1)?.matches('=').count() as u64,
                    text: r.get(2)?,
                })
            })
            .optional()
    }

    #[cfg(test)]
    pub(crate) fn insert_attachment(
        &self,
        project_id: ProjectId,
        new: NewAttachment,
    ) -> DbResult<AttachmentRef> {
        Ok(insert_on(&self.db(), project_id, &[new])?.remove(0))
    }

    pub(crate) fn views_left_out(
        &self,
        replies: &[NodeId],
    ) -> DbResult<HashMap<NodeId, Vec<ViewId>>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT n.id, v.value ->> '$.view_id'
             FROM nodes n, json_each(n.content_json, '$.replayed.views_left_out') v
             WHERE n.id IN (SELECT value FROM json_each(?1))",
        )?;
        let mut all: HashMap<NodeId, Vec<ViewId>> = HashMap::new();
        for row in stmt.query_map([to_json(&replies)], |r| Ok((r.get(0)?, r.get(1)?)))? {
            let (reply, view) = row?;
            all.entry(reply).or_default().push(view);
        }
        Ok(all)
    }

    pub(crate) fn view_attachments(
        &self,
        ids: &[AttachmentId],
    ) -> DbResult<Vec<(ViewId, AttachmentInput)>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT view_id, kind, name, media_type, data FROM attachments
             WHERE view_id IS NOT NULL AND id IN (SELECT value FROM json_each(?1)) ORDER BY id",
        )?;
        stmt.query_map([to_json(&ids)], |r| {
            let kind: String = r.get(1)?;
            let kind = serde_json::from_value(Value::String(kind)).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;
            Ok((
                r.get(0)?,
                AttachmentInput {
                    kind,
                    name: r.get(2)?,
                    media_type: r.get(3)?,
                    data: r.get(4)?,
                    upload: None,
                },
            ))
        })?
        .collect()
    }

    pub(crate) fn attachment_texts(
        &self,
        ids: &[AttachmentId],
        chars: usize,
    ) -> DbResult<HashMap<AttachmentId, String>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT id, substr(data, 1, ?2) FROM attachments
             WHERE kind != 'image'
               AND id IN (SELECT value FROM json_each(?1))",
        )?;
        stmt.query_map(params![to_json(&ids), chars as i64], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect()
    }

    pub(crate) fn get_attachment(&self, id: AttachmentId) -> DbResult<Option<Attachment>> {
        self.db()
            .query_row(
                "SELECT id, kind, name, media_type, size, data, view_id FROM attachments WHERE id = ?1",
                [id],
                |r| {
                    let kind: String = r.get(1)?;
                    let kind = serde_json::from_value(Value::String(kind)).map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(
                            1,
                            rusqlite::types::Type::Text,
                            Box::new(e),
                        )
                    })?;
                    Ok(Attachment {
                        attachment: AttachmentRef {
                            id: r.get(0)?,
                            kind,
                            name: r.get(2)?,
                            media_type: r.get(3)?,
                            size: r.get::<_, i64>(4)? as u64,
                            view_id: r.get(6)?,
                        },
                        data: r.get(5)?,
                    })
                },
            )
            .optional()
    }
}
