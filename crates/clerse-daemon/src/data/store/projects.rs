use super::{DbResult, Outcome, Refusal, Store, collections, done_on, enum_str, now_ms};
use clerse_protocol::{CollectionId, ItemState, Project, ProjectId, ProjectPatch, RulesGo};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::de::DeserializeOwned;
use serde_json::Value;

impl Store {
    pub(crate) fn list_projects(&self) -> DbResult<Vec<Project>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!("SELECT {PROJECT_COLS} FROM projects ORDER BY id"))?;
        stmt.query_map([], project_from_row)?.collect()
    }

    pub(crate) fn get_project(&self, id: ProjectId) -> DbResult<Option<Project>> {
        project_on(&self.db(), id).optional()
    }

    #[cfg(test)]
    pub(crate) fn add_project(&self, path: &str, name: &str) -> DbResult<Project> {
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

    #[cfg(test)]
    pub(crate) fn add_project_to_old(&self, path: &str) -> DbResult<ProjectId> {
        self.db().query_row(
            "INSERT INTO projects (path, name, created_at) VALUES (?1, 'p', 1) RETURNING id",
            [path],
            |r| r.get(0),
        )
    }

    pub(crate) fn project_at(&self, folder: &str) -> DbResult<Option<Project>> {
        self.db()
            .query_row(
                &format!("SELECT {PROJECT_COLS} FROM projects WHERE path = ?1 OR home = ?1"),
                [folder],
                project_from_row,
            )
            .optional()
    }

    pub(crate) fn update_project(
        &self,
        id: ProjectId,
        collection_id: Option<CollectionId>,
        state: Option<ItemState>,
        rules_go: Option<RulesGo>,
        home: Option<&str>,
    ) -> Outcome<(Project, bool)> {
        let patch = ProjectPatch {
            project_id: id,
            collection_id,
            state,
        };
        let mut db = self.db();
        let tx = db.transaction()?;
        let done = change(&tx, &patch, rules_go, home)?;
        if done.is_ok() {
            done_on(&tx, &["project.update"], &[])?;
        }
        tx.commit()?;
        Ok(done)
    }

    pub(crate) fn update_projects(
        &self,
        patches: &[ProjectPatch],
    ) -> Outcome<Vec<(Project, bool)>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let mut done = Vec::with_capacity(patches.len());
        for patch in patches {
            match change(&tx, patch, None, None)? {
                Ok(p) => done.push(p),
                Err(refused) => return Ok(Err(refused)),
            }
        }
        done_on(&tx, &["project.update_many"], &[])?;
        tx.commit()?;
        Ok(Ok(done))
    }

    pub(crate) fn restore_project(&self, id: ProjectId) -> DbResult<Option<(Project, bool)>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let changed = tx.execute(
            "UPDATE projects SET state = ?2, restored_at = ?3 WHERE id = ?1 AND state = ?4",
            params![
                id,
                enum_str(&ItemState::Active),
                now_ms(),
                enum_str(&ItemState::Archived)
            ],
        )? > 0;
        let p = project_on(&tx, id).optional()?;
        if p.is_some() {
            done_on(&tx, &["project.add"], &[id])?;
        }
        tx.commit()?;
        Ok(p.map(|p| (p, changed)))
    }
}

pub(super) fn project_on(db: &Connection, id: ProjectId) -> DbResult<Project> {
    let sql = format!("SELECT {PROJECT_COLS} FROM projects WHERE id = ?1");
    db.query_row(&sql, [id], project_from_row)
}

fn change(
    db: &Connection,
    patch: &ProjectPatch,
    rules_go: Option<RulesGo>,
    home: Option<&str>,
) -> Outcome<(Project, bool)> {
    let Some(mut p) = project_on(db, patch.project_id).optional()? else {
        return Ok(Err(Refusal::NoProject(patch.project_id)));
    };
    let before = p.clone();
    if let Some(c) = patch.collection_id {
        if !collections::is_live(db, c)? {
            return Ok(Err(Refusal::NoCollection(c)));
        }
        p.collection_id = c;
    }
    if let Some(s) = patch.state {
        p.state = s;
    }
    if let Some(r) = rules_go {
        p.rules_go = r;
    }
    if let Some(h) = home {
        p.home = Some(h.to_owned());
    }
    let changed = p != before;
    if changed {
        db.execute(
            "UPDATE projects SET collection_id = ?2, state = ?3, rules_go = ?4, home = ?5
             WHERE id = ?1",
            params![
                p.id,
                p.collection_id,
                enum_str(&p.state),
                enum_str(&p.rules_go),
                p.home
            ],
        )?;
    }
    Ok(Ok((p, changed)))
}

pub(super) const PROJECT_COLS: &str =
    "id, path, name, created_at, collection_id, state, restored_at, home, rules_go";

fn enum_at<T: DeserializeOwned>(r: &Row, at: usize) -> DbResult<T> {
    serde_json::from_value(Value::String(r.get(at)?)).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, Box::new(e))
    })
}

pub(super) fn project_from_row(r: &Row) -> DbResult<Project> {
    Ok(Project {
        id: r.get(0)?,
        path: r.get(1)?,
        name: r.get(2)?,
        created_at: r.get(3)?,
        collection_id: r.get(4)?,
        state: enum_at(r, 5)?,
        restored_at: r.get(6)?,
        home: r.get(7)?,
        rules_go: enum_at(r, 8)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_project_stamps_only_an_archived_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("t.db")).unwrap();
        let p = s.add_project("/x", "x").unwrap();
        assert_eq!(p.restored_at, None);
        assert_eq!(s.restore_project(p.id).unwrap(), Some((p.clone(), false)));
        assert_eq!(s.restore_project(99).unwrap(), None);

        s.update_project(p.id, None, Some(ItemState::Archived), None, None)
            .unwrap()
            .unwrap();
        let t0 = now_ms();
        let (back, changed) = s.restore_project(p.id).unwrap().unwrap();
        assert!(changed);
        assert_eq!(back.state, ItemState::Active);
        let stamp = back.restored_at.expect("stamped");
        assert!(stamp >= t0, "{stamp} < {t0}");
        assert_eq!(s.get_project(p.id).unwrap().unwrap(), back);

        s.update_project(p.id, None, Some(ItemState::Archived), None, None)
            .unwrap()
            .unwrap();
        let (undone, _) = s
            .update_project(p.id, None, Some(ItemState::Active), None, None)
            .unwrap()
            .unwrap();
        assert_eq!(undone.restored_at, Some(stamp));
    }
}
