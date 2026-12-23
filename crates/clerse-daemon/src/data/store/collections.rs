//! Collections: the Hub's named, ordered groups of workspaces.
//!
//! The Inbox ([`INBOX`]) is row 1: always first, never deleted or moved. `sort_order` orders
//! every row, deleted ones too, as 0, 1, 2 ... with no gaps; a collection's `position` (its list
//! index on the wire) is its rank among the live rows. Delete is soft and leaves `sort_order`
//! alone, so [`Store::restore_collection`] puts a collection back between the neighbours it had,
//! in whatever order deletes are undone; only a move renumbers. Deleted rows are never purged: a
//! restore needs them. Every change here runs under one hold of the store lock, in one
//! transaction.

use super::{DbResult, PROJECT_COLS, Store, now_ms, project_from_row};
use clerse_protocol::{Collection, CollectionId, INBOX, Project, ProjectId};
use rusqlite::{Connection, OptionalExtension, params};

/// Why the store refused a change; the daemon answers each with a typed error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The collection is unknown or deleted.
    NoCollection(CollectionId),
    /// The workspace is unknown.
    NoProject(ProjectId),
    /// The Inbox cannot be deleted or moved, and nothing moves before it.
    InboxLocked,
    /// A live collection already has that name.
    NameTaken,
    /// A move past the end of the list.
    PastTheEnd,
}

/// A store answer that the rules may refuse.
pub type Outcome<T> = DbResult<Result<T, Refusal>>;

impl Store {
    /// Every live collection, in list order (the Inbox first).
    pub fn list_collections(&self) -> DbResult<Vec<Collection>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT id, name FROM collections WHERE deleted_at IS NULL ORDER BY sort_order",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.zip(0..)
            .map(|(row, position)| row.map(|(id, name)| Collection { id, name, position }))
            .collect()
    }

    /// A new collection named `name` (trimmed and checked by the caller), last in the list.
    pub fn add_collection(&self, name: &str) -> Outcome<Collection> {
        let db = self.db();
        if name_taken(&db, name)? {
            return Ok(Err(Refusal::NameTaken));
        }
        // Last of every row, so after a deleted one at the end too.
        db.execute(
            "INSERT INTO collections (name, sort_order)
             SELECT ?1, MAX(sort_order) + 1 FROM collections",
            [name],
        )?;
        Ok(Ok(Collection {
            id: db.last_insert_rowid(),
            name: name.to_owned(),
            position: live_count(&db)? - 1,
        }))
    }

    /// Move collection `id` to list index `to`; the ones in between shift one place toward where
    /// it was. The `bool` says it moved (false: it already was at `to`).
    pub fn move_collection(&self, id: CollectionId, to: u32) -> Outcome<(Collection, bool)> {
        let mut db = self.db();
        let Some((c, from_order)) = live(&db, id)? else {
            return Ok(Err(Refusal::NoCollection(id)));
        };
        if id == INBOX || to == 0 {
            return Ok(Err(Refusal::InboxLocked));
        }
        if to >= live_count(&db)? {
            return Ok(Err(Refusal::PastTheEnd));
        }
        if c.position == to {
            return Ok(Ok((c, false)));
        }
        // It takes the order key of the live collection now at `to`, and every row between the
        // two (deleted ones too) shifts one step toward where it was: it lands just before that
        // one when moving up, just after it when moving down.
        let to_order: i64 = db.query_row(
            "SELECT sort_order FROM collections WHERE deleted_at IS NULL
              ORDER BY sort_order LIMIT 1 OFFSET ?1",
            [to],
            |r| r.get(0),
        )?;
        let tx = db.transaction()?;
        if to_order < from_order {
            tx.execute(
                "UPDATE collections SET sort_order = sort_order + 1
                  WHERE sort_order >= ?1 AND sort_order < ?2",
                params![to_order, from_order],
            )?;
        } else {
            tx.execute(
                "UPDATE collections SET sort_order = sort_order - 1
                  WHERE sort_order > ?1 AND sort_order <= ?2",
                params![from_order, to_order],
            )?;
        }
        tx.execute(
            "UPDATE collections SET sort_order = ?2 WHERE id = ?1",
            params![id, to_order],
        )?;
        tx.commit()?;
        Ok(Ok((Collection { position: to, ..c }, true)))
    }

    /// Soft-delete collection `id`: every workspace in it (archived ones too) moves to the Inbox,
    /// and the collections after it move up one place in the list. Returns those workspaces as
    /// they are now, by id.
    pub fn delete_collection(&self, id: CollectionId) -> Outcome<Vec<Project>> {
        let mut db = self.db();
        if id == INBOX {
            return Ok(Err(Refusal::InboxLocked));
        }
        if live(&db, id)?.is_none() {
            return Ok(Err(Refusal::NoCollection(id)));
        }
        let tx = db.transaction()?;
        let ids: Vec<ProjectId> = tx
            .prepare("SELECT id FROM projects WHERE collection_id = ?1 ORDER BY id")?
            .query_map([id], |r| r.get(0))?
            .collect::<DbResult<_>>()?;
        tx.execute(
            "UPDATE projects SET collection_id = ?2 WHERE collection_id = ?1",
            params![id, INBOX],
        )?;
        tx.execute(
            "UPDATE collections SET deleted_at = ?2 WHERE id = ?1",
            params![id, now_ms()],
        )?;
        let moved = projects_by_id(&tx, &ids)?;
        tx.commit()?;
        Ok(Ok(moved))
    }

    /// Undo [`Self::delete_collection`]: collection `id` comes back with its id, between the
    /// neighbours it had (those not moved since), and the workspaces of `projects` that are still
    /// in the Inbox move back into it; one filed elsewhere since stays there. Returns it and the
    /// workspaces that moved (as they are now, by id); `None` for them when it was not deleted, in
    /// which case nothing changed.
    pub fn restore_collection(
        &self,
        id: CollectionId,
        projects: &[ProjectId],
    ) -> Outcome<(Collection, Option<Vec<Project>>)> {
        let mut db = self.db();
        let Some((name, deleted)) = db
            .query_row(
                "SELECT name, deleted_at IS NOT NULL FROM collections WHERE id = ?1",
                [id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)),
            )
            .optional()?
        else {
            return Ok(Err(Refusal::NoCollection(id)));
        };
        if !deleted {
            let (c, _) = live(&db, id)?.expect("a row not deleted is live");
            return Ok(Ok((c, None)));
        }
        if name_taken(&db, &name)? {
            return Ok(Err(Refusal::NameTaken));
        }
        for &p in projects {
            let known: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM projects WHERE id = ?1)",
                [p],
                |r| r.get(0),
            )?;
            if !known {
                return Ok(Err(Refusal::NoProject(p)));
            }
        }
        let tx = db.transaction()?;
        tx.execute(
            "UPDATE collections SET deleted_at = NULL WHERE id = ?1",
            [id],
        )?;
        let mut ids = Vec::new();
        for &p in projects {
            // Only from the Inbox, where the delete put it (and once, if listed twice).
            let n = tx.execute(
                "UPDATE projects SET collection_id = ?2 WHERE id = ?1 AND collection_id = ?3",
                params![p, id, INBOX],
            )?;
            if n > 0 {
                ids.push(p);
            }
        }
        ids.sort_unstable();
        let moved = projects_by_id(&tx, &ids)?;
        let (c, _) = live(&tx, id)?.expect("just restored");
        tx.commit()?;
        Ok(Ok((c, Some(moved))))
    }

    /// [`Store::add_project`] that files a NEW workspace in collection `id` (H8a: the Hub's New
    /// adds to the viewed collection). A path that is a workspace already returns it as it is,
    /// in its own collection, whatever `id` is; only a new one needs `id` to be live.
    pub fn add_project_in(&self, path: &str, name: &str, id: CollectionId) -> Outcome<Project> {
        let db = self.db();
        let sql = format!("SELECT {PROJECT_COLS} FROM projects WHERE path = ?1");
        if let Some(p) = db.query_row(&sql, [path], project_from_row).optional()? {
            return Ok(Ok(p));
        }
        if !is_live(&db, id)? {
            return Ok(Err(Refusal::NoCollection(id)));
        }
        db.execute(
            "INSERT INTO projects (path, name, created_at, collection_id) VALUES (?1, ?2, ?3, ?4)",
            params![path, name, now_ms(), id],
        )?;
        Ok(Ok(db.query_row(&sql, [path], project_from_row)?))
    }
}

/// True when `id` is a collection that is not deleted.
pub(super) fn is_live(db: &Connection, id: CollectionId) -> DbResult<bool> {
    Ok(live(db, id)?.is_some())
}

/// Live collection `id` with its list index, and its order key.
fn live(db: &Connection, id: CollectionId) -> DbResult<Option<(Collection, i64)>> {
    db.query_row(
        "SELECT c.id, c.name, c.sort_order,
                (SELECT COUNT(*) FROM collections b
                  WHERE b.deleted_at IS NULL AND b.sort_order < c.sort_order)
           FROM collections c WHERE c.id = ?1 AND c.deleted_at IS NULL",
        [id],
        |r| {
            let c = Collection {
                id: r.get(0)?,
                name: r.get(1)?,
                position: r.get(3)?,
            };
            Ok((c, r.get(2)?))
        },
    )
    .optional()
}

fn live_count(db: &Connection) -> DbResult<u32> {
    db.query_row(
        "SELECT COUNT(*) FROM collections WHERE deleted_at IS NULL",
        [],
        |r| r.get(0),
    )
}

/// Exact, case-sensitive match among live collections (the `collections_live_name` index).
fn name_taken(db: &Connection, name: &str) -> DbResult<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM collections WHERE name = ?1 AND deleted_at IS NULL)",
        [name],
        |r| r.get(0),
    )
}

fn projects_by_id(db: &Connection, ids: &[ProjectId]) -> DbResult<Vec<Project>> {
    let mut stmt = db.prepare(&format!(
        "SELECT {PROJECT_COLS} FROM projects WHERE id = ?1"
    ))?;
    ids.iter()
        .map(|&id| stmt.query_row([id], project_from_row))
        .collect()
}

#[cfg(test)]
mod tests;
