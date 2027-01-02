use super::{DbResult, PROJECT_COLS, Store, done_on, enum_str, now_ms, project_from_row};
use clerse_protocol::{Collection, CollectionId, INBOX, Project, ProjectId, RulesGo};
use rusqlite::{Connection, OptionalExtension, params};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    NoCollection(CollectionId),
    NoProject(ProjectId),
    InboxLocked,
    NameTaken,
    PastTheEnd,
}

pub(crate) type Outcome<T> = DbResult<Result<T, Refusal>>;

impl Store {
    pub(crate) fn list_collections(&self) -> DbResult<Vec<Collection>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT id, name FROM collections WHERE deleted_at IS NULL ORDER BY sort_order",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.zip(0..)
            .map(|(row, position)| row.map(|(id, name)| Collection { id, name, position }))
            .collect()
    }

    pub(crate) fn add_collection(&self, name: &str) -> Outcome<Collection> {
        self.in_one(|db| {
            if name_taken(db, name)? {
                return Ok(Err(Refusal::NameTaken));
            }
            db.execute(
                "INSERT INTO collections (name, sort_order)
                 SELECT ?1, MAX(sort_order) + 1 FROM collections",
                [name],
            )?;
            let id = db.last_insert_rowid();
            done_on(db, &["collection.add"], &[id])?;
            Ok(Ok(Collection {
                id,
                name: name.to_owned(),
                position: live_count(db)? - 1,
            }))
        })
    }

    pub(crate) fn move_collection(&self, id: CollectionId, to: u32) -> Outcome<(Collection, bool)> {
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
        done_on(&tx, &["collection.move"], &[])?;
        tx.commit()?;
        Ok(Ok((Collection { position: to, ..c }, true)))
    }

    pub(crate) fn delete_collection(&self, id: CollectionId) -> Outcome<Vec<Project>> {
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
        done_on(&tx, &["collection.delete"], &ids)?;
        tx.commit()?;
        Ok(Ok(moved))
    }

    pub(crate) fn restore_collection(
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
        done_on(&tx, &["collection.restore"], &[])?;
        tx.commit()?;
        Ok(Ok((c, Some(moved))))
    }

    pub(crate) fn add_project_in(
        &self,
        path: &str,
        name: &str,
        id: CollectionId,
        home: Option<&str>,
    ) -> Outcome<Project> {
        let mut db = self.db();
        let sql = format!("SELECT {PROJECT_COLS} FROM projects WHERE path = ?1");
        if let Some(p) = db.query_row(&sql, [path], project_from_row).optional()? {
            return Ok(Ok(p));
        }
        if !is_live(&db, id)? {
            return Ok(Err(Refusal::NoCollection(id)));
        }
        let rules_go = match home {
            Some(_) => RulesGo::Clerse,
            None => RulesGo::Repo,
        };
        let tx = db.transaction()?;
        tx.execute(
            "INSERT INTO projects (path, name, created_at, collection_id, home, rules_go)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![path, name, now_ms(), id, home, enum_str(&rules_go)],
        )?;
        let added = tx.query_row(&sql, [path], project_from_row)?;
        done_on(&tx, &["project.add", "project.create"], &[added.id])?;
        tx.commit()?;
        Ok(Ok(added))
    }
}

pub(super) fn is_live(db: &Connection, id: CollectionId) -> DbResult<bool> {
    Ok(live(db, id)?.is_some())
}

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
