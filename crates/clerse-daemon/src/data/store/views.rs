use super::erased_plans::{empty_log, forget_plans_no_card_shows};
use super::path::{in_chat_sql, newest_reply_in_chat};
use super::plans::{PlanRow, plan_at, plan_shown_in};
use super::settings::set_setting_on;
use super::{
    DbResult, NODE_SELECT, Store, done_on, enum_str, is_hidden_db, node_from_row, now_ms, to_json,
};
use clerse_protocol::{
    Node, NodeContent, NodeId, ProjectId, ToolCall, View, ViewId, ViewItem, ViewKind, ViewState,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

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
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(
            "INSERT INTO views (project_id, node_id, linked_id, state, item_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![project_id, node_id, linked_id, enum_str(&state), to_json(&item), now],
        )?;
        let mut view = View {
            id: tx.last_insert_rowid(),
            project_id,
            node_id,
            linked_id,
            state,
            item,
            place: None,
            calls: vec![],
            plan: vec![],
            created_at: now,
            updated_at: now,
        };
        fill_unlisted(&tx, &mut view)?;
        done_on(&tx, &["view.create"], &[view.id])?;
        tx.commit()?;
        Ok(view)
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
            fill_unlisted(&db, v)?;
        }
        Ok(view)
    }

    pub(crate) fn cards_showing(&self, nodes: &HashSet<NodeId>) -> DbResult<Vec<ViewId>> {
        let nodes: Vec<NodeId> = nodes.iter().copied().collect();
        cards_showing(&self.db(), &nodes)
    }

    pub(crate) fn views_with_the_plan_of(
        &self,
        project_id: ProjectId,
        node: NodeId,
    ) -> DbResult<Vec<ViewId>> {
        let db = self.db();
        let mut told = vec![];
        for card in progress_cards(&db, project_id)? {
            if unlisted_plan(&db, &card)?.is_some_and(|(owner, ..)| owner == node) {
                told.push(card.id);
            }
        }
        Ok(told)
    }

    pub(crate) fn list_views(&self, project_id: ProjectId) -> DbResult<Vec<View>> {
        let db = self.snapshot()?.db;
        let mut stmt = db.prepare(&format!(
            "{VIEW_SELECT} WHERE project_id = ?1 AND deleted_at IS NULL ORDER BY id"
        ))?;
        stmt.query_map([project_id], view_from_row)?
            .map(|v| {
                let mut v = v?;
                fill_unlisted(&db, &mut v)?;
                Ok(v)
            })
            .collect()
    }

    pub(crate) fn paths_on_cards(&self, project_id: ProjectId) -> DbResult<Vec<String>> {
        let db = self.snapshot()?.db;
        let mut stmt = db.prepare(
            "SELECT item_json ->> '$.path' AS path FROM views
             WHERE project_id = ?1 AND deleted_at IS NULL AND state != 'closed'
               AND path IS NOT NULL",
        )?;
        stmt.query_map([project_id], |r| r.get(0))?.collect()
    }

    pub(crate) fn save_view(&self, v: &mut View) -> DbResult<()> {
        v.updated_at = now_ms();
        let mut db = self.db();
        let tx = db.transaction()?;
        fill_unlisted(&tx, v)?;
        tx.execute(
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
        done_on(&tx, &["view.create", "view.update"], &[v.id])?;
        tx.commit()
    }

    pub(crate) fn soft_delete_view(&self, id: ViewId) -> DbResult<bool> {
        let mut db = self.db();
        let mut tx = db.transaction()?;
        let deleted = tx.execute(
            "UPDATE views SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now_ms()],
        )? > 0;
        let forgot = forget_plans_no_card_shows(&mut tx)?;
        done_on(&tx, &["view.delete"], &[])?;
        tx.commit()?;
        if forgot && let Err(e) = empty_log(&db) {
            eprintln!("clerse-daemon: View {id} is deleted, and its plan of an erased chat: {e}");
        }
        Ok(deleted)
    }

    pub(crate) fn restore_view(&self, id: ViewId) -> DbResult<bool> {
        self.in_one(|db| {
            let back =
                "UPDATE views SET deleted_at = NULL WHERE id = ?1 AND deleted_at IS NOT NULL";
            let is_back = db.execute(back, [id])? > 0;
            if is_back {
                done_on(db, &["view.restore"], &[])?;
            }
            Ok(is_back)
        })
    }
}

const VIEW_SELECT: &str = "SELECT id, project_id, node_id, linked_id, state, item_json,
    created_at, updated_at, place_json FROM views";

const CARDS_SHOWING: &str = "SELECT id FROM views
    WHERE deleted_at IS NULL
      AND project_id IN (SELECT project_id FROM nodes WHERE id IN (SELECT value FROM json_each(?1)))
      AND CASE WHEN item_json ->> '$.kind' = 'progress'
               THEN coalesce(item_json ->> '$.node_id', node_id)
               WHEN item_json ->> '$.tool_use_id' IS NOT NULL
               THEN item_json ->> '$.node_id' END IN (SELECT value FROM json_each(?1))
    ORDER BY id";

const NEWEST_WHEN_HIDDEN: &str = "newest_when_hidden";

pub(super) struct ProgressCard {
    pub id: ViewId,
    pub pinned_to: Option<NodeId>,
    pub made_at: Option<NodeId>,
}

pub(super) fn progress_cards(db: &Connection, project: ProjectId) -> DbResult<Vec<ProgressCard>> {
    db.prepare_cached(
        "SELECT id, item_json ->> '$.node_id', node_id FROM views
         WHERE project_id = ?1 AND deleted_at IS NULL AND item_json ->> '$.kind' = 'progress'",
    )?
    .query_map([project], |r| {
        Ok(ProgressCard {
            id: r.get(0)?,
            pinned_to: r.get(1)?,
            made_at: r.get(2)?,
        })
    })?
    .collect()
}

pub(super) fn cards_showing(db: &Connection, nodes: &[NodeId]) -> DbResult<Vec<ViewId>> {
    db.prepare_cached(CARDS_SHOWING)?
        .query_map([to_json(&nodes)], |r| r.get(0))?
        .collect()
}

fn fill_unlisted(db: &Connection, v: &mut View) -> DbResult<()> {
    v.calls = unlisted_calls(db, &v.item)?;
    v.plan = vec![];
    if v.item.kind == ViewKind::Progress {
        let card = ProgressCard {
            id: v.id,
            pinned_to: v.item.node_id,
            made_at: v.node_id,
        };
        v.plan = unlisted_plan(db, &card)?.map_or_default(|(_, tasks, _)| tasks);
    }
    Ok(())
}

pub(super) fn unlisted_plan(db: &Connection, card: &ProgressCard) -> DbResult<Option<PlanRow>> {
    let shown_at = match (card.pinned_to, card.made_at) {
        (Some(pin), _) => pin,
        (None, Some(made_at)) if is_hidden_db(db, made_at)? => {
            newest_when_hidden(db, card.id)?.unwrap_or(made_at)
        }
        _ => return Ok(None),
    };
    plan_at(db, shown_at, None)
}

fn newest_when_hidden(db: &Connection, card: ViewId) -> DbResult<Option<NodeId>> {
    db.prepare_cached(
        "SELECT CAST(value_json AS INTEGER) FROM settings
         WHERE scope = 'view:' || ?1 AND key = ?2",
    )?
    .query_row(params![card, NEWEST_WHEN_HIDDEN], |r| r.get(0))
    .optional()
}

pub(super) fn keep_newest_for_cards_under(db: &Connection, node: NodeId) -> DbResult<()> {
    if is_hidden_db(db, node)? {
        return Ok(());
    }
    let cards: Vec<ViewId> = db
        .prepare_cached(
            "WITH RECURSIVE going(id) AS (
                 SELECT id FROM nodes WHERE COALESCE(resend_of, id) =
                     (SELECT COALESCE(resend_of, id) FROM nodes WHERE id = ?1)
                 UNION ALL SELECT n.id FROM going JOIN nodes n ON n.parent_id = going.id
                 WHERE n.deleted_at IS NULL)
             SELECT id FROM views
             WHERE node_id IN going AND item_json ->> '$.kind' = 'progress'",
        )?
        .query_map([node], |r| r.get(0))?
        .collect::<DbResult<_>>()?;
    if cards.is_empty() {
        return Ok(());
    }
    let newest = newest_reply_in_chat(db, node)?.into();
    for card in cards {
        set_setting_on(db, &format!("view:{card}"), NEWEST_WHEN_HIDDEN, &newest)?;
    }
    Ok(())
}

pub(super) fn following_cards_sql() -> String {
    in_chat_sql(
        "SELECT id FROM views WHERE node_id IN chat AND item_json ->> '$.kind' = 'progress'
                                AND item_json ->> '$.node_id' IS NULL",
    )
}

pub(super) fn cards_without_steps(db: &Connection, chat: NodeId) -> DbResult<Vec<ViewId>> {
    if plan_shown_in(db, chat)?.is_some() {
        return Ok(vec![]);
    }
    db.prepare_cached(&following_cards_sql())?
        .query_map([chat], |r| r.get(0))?
        .collect()
}

pub(super) fn bind_to_plan(db: &Connection, card: ViewId, plan: NodeId) -> DbResult<()> {
    db.execute(
        "UPDATE views SET item_json = json_set(item_json, '$.node_id', ?2) WHERE id = ?1",
        [card, plan],
    )?;
    Ok(())
}

pub(super) fn count_new_items(written: &mut HashMap<ViewId, u64>, cards: &[ViewId]) {
    for &card in cards {
        *written.entry(card).or_default() += 1;
    }
}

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
        plan: vec![],
        created_at: r.get(6)?,
        updated_at: r.get(7)?,
    })
}
