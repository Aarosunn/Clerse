use super::{DbResult, NODE_SELECT, Store, enum_str, is_hidden_db, node_from_row, now_ms, to_json};
use clerse_protocol::{
    Node, NodeContent, NodeId, ProjectId, ToolCall, View, ViewId, ViewItem, ViewState,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

impl Store {
    pub(crate) fn insert_view(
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
        let id = db.last_insert_rowid();
        Ok(View {
            id,
            project_id,
            node_id,
            linked_id,
            state,
            calls: unlisted_calls(&db, &item)?,
            item,
            place: None,
            created_at: now,
            updated_at: now,
        })
    }

    pub(crate) fn get_view(&self, id: ViewId) -> DbResult<Option<View>> {
        let db = self.db();
        let mut view = db
            .query_row(
                &format!("{VIEW_SELECT} WHERE id = ?1 AND deleted_at IS NULL"),
                [id],
                view_from_row,
            )
            .optional()?;
        if let Some(v) = &mut view {
            v.calls = unlisted_calls(&db, &v.item)?;
        }
        Ok(view)
    }

    pub(crate) fn views_at(
        &self,
        project_id: ProjectId,
    ) -> DbResult<Vec<(ViewId, [Option<NodeId>; 2])>> {
        self.db()
            .prepare_cached(
                "SELECT id, node_id, linked_id FROM views
                 WHERE project_id = ?1 AND deleted_at IS NULL",
            )?
            .query_map([project_id], |r| Ok((r.get(0)?, [r.get(1)?, r.get(2)?])))?
            .collect()
    }

    pub(crate) fn list_views(&self, project_id: ProjectId) -> DbResult<Vec<View>> {
        let db = self.snapshot()?.db;
        let mut stmt = db.prepare(&format!(
            "{VIEW_SELECT} WHERE project_id = ?1 AND deleted_at IS NULL ORDER BY id"
        ))?;
        stmt.query_map([project_id], view_from_row)?
            .map(|v| {
                let mut v = v?;
                v.calls = unlisted_calls(&db, &v.item)?;
                Ok(v)
            })
            .collect()
    }

    pub(crate) fn save_view(&self, v: &mut View) -> DbResult<()> {
        v.updated_at = now_ms();
        let db = self.db();
        v.calls = unlisted_calls(&db, &v.item)?;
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

    pub(crate) fn soft_delete_view(&self, id: ViewId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE views SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now_ms()],
        )? > 0)
    }

    pub(crate) fn restore_view(&self, id: ViewId) -> DbResult<bool> {
        Ok(self.db().execute(
            "UPDATE views SET deleted_at = NULL WHERE id = ?1 AND deleted_at IS NOT NULL",
            [id],
        )? > 0)
    }
}

const VIEW_SELECT: &str = "SELECT id, project_id, node_id, linked_id, state, item_json,
    created_at, updated_at, place_json FROM views";

fn unlisted_calls(db: &Connection, item: &ViewItem) -> DbResult<Vec<ToolCall>> {
    let (Some(node), Some(call)) = (item.node_id, &item.tool_use_id) else {
        return Ok(vec![]);
    };
    let agents = db
        .prepare_cached("SELECT agent_id IS NOT NULL FROM nodes WHERE id = ?1")?
        .query_row([node], |r| r.get(0))
        .optional()?;
    if agents != Some(true) && !is_hidden_db(db, node)? {
        return Ok(vec![]);
    }
    let node = db
        .query_row(
            &format!("{NODE_SELECT} WHERE id = ?1"),
            [node],
            node_from_row,
        )
        .optional()?;
    let Some(Node { content, .. }) = node else {
        return Ok(vec![]);
    };
    Ok(calls_shown(&content, call)
        .into_iter()
        .map(|i| content.tools[i].clone())
        .collect())
}

pub(super) fn calls_shown(content: &NodeContent, call: &str) -> Vec<usize> {
    let at = content.tools.iter().position(|t| t.id == call);
    at.map_or(vec![], |at| content.diff_of(at))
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
        calls: vec![],
        created_at: r.get(6)?,
        updated_at: r.get(7)?,
    })
}
