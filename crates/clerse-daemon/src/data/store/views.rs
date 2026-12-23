//! The `views` table: what is pinned on the canvas.

use super::{DbResult, NODE_SELECT, Store, enum_str, is_hidden_db, node_from_row, now_ms, to_json};
use clerse_protocol::{NodeId, ProjectId, ToolCall, View, ViewId, ViewItem, ViewState};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

impl Store {
    // ---------- views ----------

    pub fn insert_view(
        &self,
        project_id: ProjectId,
        node_id: Option<NodeId>,
        linked_id: Option<NodeId>,
        state: ViewState,
        item: ViewItem,
    ) -> DbResult<View> {
        let now = now_ms();
        let db = self.db();
        db.execute(
            "INSERT INTO views (project_id, node_id, linked_id, state, item_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![project_id, node_id, linked_id, enum_str(&state), to_json(&item), now],
        )?;
        Ok(View {
            id: db.last_insert_rowid(),
            project_id,
            node_id,
            linked_id,
            state,
            item,
            place: None,
            call: None,
            created_at: now,
            updated_at: now,
        })
    }

    /// A View that is not deleted.
    pub fn get_view(&self, id: ViewId) -> DbResult<Option<View>> {
        let db = self.db();
        let mut view = db
            .query_row(
                &format!("{VIEW_SELECT} WHERE id = ?1 AND deleted_at IS NULL"),
                [id],
                view_from_row,
            )
            .optional()?;
        if let Some(v) = &mut view {
            v.call = hidden_call(&db, &v.item)?;
        }
        Ok(view)
    }

    /// Oldest first, deleted ones left out.
    pub fn list_views(&self, project_id: ProjectId) -> DbResult<Vec<View>> {
        let db = self.snapshot()?.db;
        let mut stmt = db.prepare(&format!(
            "{VIEW_SELECT} WHERE project_id = ?1 AND deleted_at IS NULL ORDER BY id"
        ))?;
        stmt.query_map([project_id], view_from_row)?
            .map(|v| {
                let mut v = v?;
                v.call = hidden_call(&db, &v.item)?;
                Ok(v)
            })
            .collect()
    }

    /// Writes the mutable fields (link, state, item, place) and stamps `updated_at` on `v`, and
    /// the `call` its item has now.
    pub fn save_view(&self, v: &mut View) -> DbResult<()> {
        v.updated_at = now_ms();
        let db = self.db();
        v.call = hidden_call(&db, &v.item)?;
        db.execute(
            "UPDATE views SET linked_id = ?2, state = ?3, item_json = ?4, place_json = ?5,
                    updated_at = ?6 WHERE id = ?1",
            params![
                v.id,
                v.linked_id,
                enum_str(&v.state),
                to_json(&v.item),
                v.place.as_ref().map(to_json),
                v.updated_at
            ],
        )?;
        Ok(())
    }

    /// Stamps `deleted_at`; false when unknown or already deleted.
    pub fn soft_delete_view(&self, id: ViewId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE views SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now_ms()],
        )? > 0)
    }

    pub fn restore_view(&self, id: ViewId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE views SET deleted_at = NULL WHERE id = ?1 AND deleted_at IS NOT NULL",
            [id],
        )? > 0)
    }
}

const VIEW_SELECT: &str = "SELECT id, project_id, node_id, linked_id, state, item_json,
    created_at, updated_at, place_json FROM views";

/// [`View::call`]: the tool call `item` shows, when its reply is in a deleted branch.
fn hidden_call(db: &Connection, item: &ViewItem) -> DbResult<Option<ToolCall>> {
    let (Some(node), Some(call)) = (item.node_id, &item.tool_use_id) else {
        return Ok(None);
    };
    if !is_hidden_db(db, node)? {
        return Ok(None);
    }
    let node = db
        .query_row(
            &format!("{NODE_SELECT} WHERE id = ?1"),
            [node],
            node_from_row,
        )
        .optional()?;
    Ok(node.and_then(|n| n.content.tools.into_iter().find(|t| t.id == *call)))
}

fn view_from_row(r: &Row) -> DbResult<View> {
    let bad = |i: usize, e: serde_json::Error| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
    };
    let state: String = r.get(4)?;
    let item: String = r.get(5)?;
    let place: Option<String> = r.get(8)?;
    Ok(View {
        id: r.get(0)?,
        project_id: r.get(1)?,
        node_id: r.get(2)?,
        linked_id: r.get(3)?,
        state: serde_json::from_value(Value::String(state)).map_err(|e| bad(4, e))?,
        item: serde_json::from_str(&item).map_err(|e| bad(5, e))?,
        place: place
            .map(|p| serde_json::from_str(&p).map_err(|e| bad(8, e)))
            .transpose()?,
        call: None, // the caller's (`hidden_call`)
        created_at: r.get(6)?,
        updated_at: r.get(7)?,
    })
}
