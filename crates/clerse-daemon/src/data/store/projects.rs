//! The `projects` table: the workspaces.

use super::{DbResult, Outcome, Refusal, Store, collections, enum_str, now_ms};
use clerse_protocol::{CollectionId, ItemState, Project, ProjectId, ProjectPatch};
use rusqlite::{OptionalExtension, Row, params};
use serde_json::Value;

impl Store {
    // ---------- projects ----------

    /// Every project, archived ones included.
    pub fn list_projects(&self) -> DbResult<Vec<Project>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!("SELECT {PROJECT_COLS} FROM projects ORDER BY id"))?;
        stmt.query_map([], project_from_row)?.collect()
    }

    pub fn get_project(&self, id: ProjectId) -> DbResult<Option<Project>> {
        self.db()
            .query_row(
                &format!("SELECT {PROJECT_COLS} FROM projects WHERE id = ?1"),
                [id],
                project_from_row,
            )
            .optional()
    }

    /// Idempotent: an existing path returns the existing row.
    pub fn add_project(&self, path: &str, name: &str) -> DbResult<Project> {
        let db = self.db();
        db.execute(
            "INSERT OR IGNORE INTO projects (path, name, created_at) VALUES (?1, ?2, ?3)",
            params![path, name, now_ms()],
        )?;
        db.query_row(
            &format!("SELECT {PROJECT_COLS} FROM projects WHERE path = ?1"),
            [path],
            project_from_row,
        )
    }

    /// The workspace of folder `path` (canonical), if it has one.
    pub fn project_at(&self, path: &str) -> DbResult<Option<Project>> {
        self.db()
            .query_row(
                &format!("SELECT {PROJECT_COLS} FROM projects WHERE path = ?1"),
                [path],
                project_from_row,
            )
            .optional()
    }

    /// Set what is given of a workspace's owner fields: the collection it is in, its state. The
    /// `bool` says something changed. One patch of [`Self::update_projects`].
    pub fn update_project(
        &self,
        id: ProjectId,
        collection_id: Option<CollectionId>,
        state: Option<ItemState>,
    ) -> Outcome<(Project, bool)> {
        let patch = ProjectPatch {
            project_id: id,
            collection_id,
            state,
        };
        Ok(self
            .update_projects(&[patch])?
            .map(|mut done| done.pop().expect("one patch, one answer")))
    }

    /// Apply each patch in order (`project.update_many`): every one is read, checked and written
    /// under ONE hold of the store lock and in one transaction, so a collection deleted meanwhile
    /// cannot be set, and a refusal anywhere leaves every workspace as it was. Returns each
    /// workspace as it is now, with whether it changed (its row is written only then).
    pub fn update_projects(&self, patches: &[ProjectPatch]) -> Outcome<Vec<(Project, bool)>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let mut done = Vec::with_capacity(patches.len());
        for patch in patches {
            let Some(mut p) = tx
                .query_row(
                    &format!("SELECT {PROJECT_COLS} FROM projects WHERE id = ?1"),
                    [patch.project_id],
                    project_from_row,
                )
                .optional()?
            else {
                // Dropping `tx` rolls back the patches before this one.
                return Ok(Err(Refusal::NoProject(patch.project_id)));
            };
            let before = p.clone();
            if let Some(c) = patch.collection_id {
                if !collections::is_live(&tx, c)? {
                    return Ok(Err(Refusal::NoCollection(c)));
                }
                p.collection_id = c;
            }
            if let Some(s) = patch.state {
                p.state = s;
            }
            let changed = p != before;
            if changed {
                tx.execute(
                    "UPDATE projects SET collection_id = ?2, state = ?3 WHERE id = ?1",
                    params![p.id, p.collection_id, enum_str(&p.state)],
                )?;
            }
            done.push((p, changed));
        }
        tx.commit()?;
        Ok(Ok(done))
    }

    /// Bring archived workspace `id` back (adding its folder again, or a send in it): active,
    /// with `restored_at` = now so the Hub's Recent shows it on top. An active one is returned
    /// as it is (`false`: nothing changed). Not the undo of an archive: that is
    /// [`Store::update_project`], which leaves `restored_at` alone. `None` for an unknown id.
    pub fn restore_project(&self, id: ProjectId) -> DbResult<Option<(Project, bool)>> {
        let db = self.db();
        let changed = db.execute(
            "UPDATE projects SET state = ?2, restored_at = ?3 WHERE id = ?1 AND state = ?4",
            params![
                id,
                enum_str(&ItemState::Active),
                now_ms(),
                enum_str(&ItemState::Archived)
            ],
        )? > 0;
        let p = db
            .query_row(
                &format!("SELECT {PROJECT_COLS} FROM projects WHERE id = ?1"),
                [id],
                project_from_row,
            )
            .optional()?;
        Ok(p.map(|p| (p, changed)))
    }
}

pub(super) const PROJECT_COLS: &str =
    "id, path, name, created_at, collection_id, state, restored_at";

pub(super) fn project_from_row(r: &Row) -> DbResult<Project> {
    let state: String = r.get(5)?;
    Ok(Project {
        id: r.get(0)?,
        path: r.get(1)?,
        name: r.get(2)?,
        created_at: r.get(3)?,
        collection_id: r.get(4)?,
        state: serde_json::from_value(Value::String(state)).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
        })?,
        restored_at: r.get(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// H8a fix: a restore (adding the folder again, a send) stamps `restored_at`; an active
    /// workspace is left alone, and an archive's undo (`update_project`) keeps the stamp it had,
    /// so `u` puts a canvas back where it was in Recent.
    #[test]
    fn restore_project_stamps_only_an_archived_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.db")).unwrap();
        let p = s.add_project("/x", "x").unwrap();
        assert_eq!(p.restored_at, None);
        assert_eq!(s.restore_project(p.id).unwrap(), Some((p.clone(), false)));
        assert_eq!(s.restore_project(99).unwrap(), None);

        s.update_project(p.id, None, Some(ItemState::Archived))
            .unwrap()
            .unwrap();
        let t0 = now_ms();
        let (back, changed) = s.restore_project(p.id).unwrap().unwrap();
        assert!(changed);
        assert_eq!(back.state, ItemState::Active);
        let stamp = back.restored_at.expect("stamped");
        assert!(stamp >= t0, "{stamp} < {t0}");
        assert_eq!(s.get_project(p.id).unwrap().unwrap(), back);

        // Archive and undo it: still the first restore's stamp.
        s.update_project(p.id, None, Some(ItemState::Archived))
            .unwrap()
            .unwrap();
        let (undone, _) = s
            .update_project(p.id, None, Some(ItemState::Active))
            .unwrap()
            .unwrap();
        assert_eq!(undone.restored_at, Some(stamp));
    }
}
